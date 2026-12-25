//! Walks a folder in parallel into a compact tree sorted by size.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
};

use rayon::prelude::*;

/// Items below both this size and 1% of their folder are merged into one `Kind::Small` node.
const SMALL: u64 = 64 << 10;

/// Folders below this size keep only their totals; `Node::graft` adds what is inside when one is
/// opened. Together with `SMALL` this keeps the tree of a disk with millions of files to a few
/// MB, and still everything can be looked at.
const COLLAPSED: u64 = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Small,
}

#[derive(Debug)]
pub struct Node {
    pub name: Box<OsStr>,
    /// Bytes allocated on disk, not the apparent length.
    pub size: u64,
    pub files: u32,
    pub kind: Kind,
    /// Largest first.
    pub children: Box<[Node]>,
}

impl Node {
    pub fn opens(&self) -> bool {
        self.kind == Kind::Dir && self.size > 0
    }

    /// Whether the contents were left out of the tree.
    pub fn collapsed(&self) -> bool {
        self.opens() && self.children.is_empty()
    }

    /// Puts a new scan of the folder at `path` in its place. The folder may have changed since,
    /// so the totals of the folders around it are corrected too.
    pub fn graft(&mut self, path: &[usize], fresh: Node) {
        if let Some((&index, rest)) = path.split_first() {
            let child = &mut self.children[index];
            let (size, files) = (child.size, child.files);
            child.graft(rest, fresh);
            self.size = self.size - size + child.size;
            self.files = (self.files - files).saturating_add(child.files);
        } else {
            self.size = fresh.size;
            self.files = fresh.files;
            self.children = fresh.children;
        }
    }
}

/// Counters the interface reads while the scan runs.
#[derive(Default)]
pub struct Progress {
    /// The scanned folder's own subfolders and the bytes found in each so far.
    pub top: OnceLock<Vec<(OsString, AtomicU64)>>,
    pub files: AtomicU64,
    pub denied: AtomicU64,
    pub cancel: AtomicBool,
}

struct Walk<'a> {
    device: u64,
    /// Files with several hard links, by inode, so each is counted once.
    links: Mutex<HashSet<u64>>,
    /// Files that share their blocks with copies, by APFS clone id, for the same reason.
    clones: Mutex<HashSet<u64>>,
    progress: &'a Progress,
}

/// Scans `root` without following symlinks or leaving its filesystem.
pub fn scan(root: &Path, progress: &Progress) -> io::Result<Node> {
    // Unreadable folders further down are only counted; the root itself is an error.
    fs::read_dir(root)?;
    let meta = fs::metadata(root)?;
    let walk = Walk {
        device: meta.dev(),
        links: Mutex::default(),
        clones: Mutex::default(),
        progress,
    };
    // Rayon can nest a stolen folder's walk on top of a waiting one, so stacks get deep. Only
    // touched pages count as memory, and the pool is dropped when the scan ends.
    let pool = rayon::ThreadPoolBuilder::new()
        .stack_size(64 << 20)
        .build()
        .map_err(io::Error::other)?;
    Ok(pool.install(|| walk.dir(root, root.as_os_str().into(), allocated(&meta), None)))
}

impl Walk<'_> {
    fn dir(&self, path: &Path, name: OsString, own: u64, live: Option<&AtomicU64>) -> Node {
        let (mut size, mut files) = (own, 0u32);
        let (mut children, mut dirs) = (Vec::new(), Vec::new());
        match fs::read_dir(path) {
            Ok(entries) if !self.progress.cancel.load(Relaxed) => {
                for entry in entries.flatten() {
                    let Ok(meta) = entry.metadata() else { continue };
                    if meta.is_dir() {
                        if meta.dev() == self.device && !skipped(&entry.path(), &meta) {
                            dirs.push((entry.file_name(), allocated(&meta)));
                        }
                        continue;
                    }
                    let mut bytes = allocated(&meta);
                    let linked = meta.nlink() > 1 && !first(&self.links, meta.ino());
                    // Asking about every tiny file would slow the scan for next to nothing.
                    let cloned =
                        || clone_id(&entry.path()).is_some_and(|id| !first(&self.clones, id));
                    if linked || (bytes >= SMALL && cloned()) {
                        bytes = 0;
                    }
                    size += bytes;
                    files += 1;
                    children.push(Node {
                        name: entry.file_name().into(),
                        size: bytes,
                        files: 1,
                        kind: Kind::File,
                        children: Box::default(),
                    });
                }
            }
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                self.progress.denied.fetch_add(1, Relaxed);
            }
            _ => {}
        }
        self.progress.files.fetch_add(files.into(), Relaxed);

        let subtrees: Vec<Node> = if let Some(live) = live {
            live.fetch_add(size, Relaxed);
            dirs.into_par_iter()
                .map(|(name, own)| self.dir(&path.join(&name), name, own, Some(live)))
                .collect()
        } else {
            // Of several clones the first one found gets the bytes. macOS keeps clones of running
            // apps in /private, so that goes last and the space shows up under the real app.
            dirs.sort_by_key(|(name, _)| name == "private");
            let private = dirs.partition_point(|(name, _)| name != "private");
            let top = self.progress.top.get_or_init(|| {
                dirs.iter()
                    .map(|(name, _)| (name.clone(), AtomicU64::new(0)))
                    .collect()
            });
            let walk = |dirs: Vec<(OsString, u64)>, top: &[(OsString, AtomicU64)]| -> Vec<Node> {
                dirs.into_par_iter()
                    .zip(top)
                    .map(|((name, own), (_, live))| {
                        self.dir(&path.join(&name), name, own, Some(live))
                    })
                    .collect()
            };
            let last = dirs.split_off(private);
            let mut subtrees = walk(dirs, &top[..private]);
            subtrees.extend(walk(last, &top[private..]));
            subtrees
        };
        for node in &subtrees {
            size += node.size;
            files = files.saturating_add(node.files);
        }
        children.extend(subtrees);
        Node {
            name: name.into(),
            size,
            files,
            kind: Kind::Dir,
            children: if live.is_none() || size >= COLLAPSED {
                roll_up(children, size)
            } else {
                Box::default()
            },
        }
    }
}

/// Merges the small children into one node and sorts the rest, largest first.
fn roll_up(mut children: Vec<Node>, total: u64) -> Box<[Node]> {
    let floor = SMALL.min(total / 100).max(1);
    let (mut size, mut files) = (0, 0u32);
    children.retain(|child| {
        let keep = child.size >= floor;
        if !keep {
            size += child.size;
            files = files.saturating_add(child.files);
        }
        keep
    });
    if size > 0 {
        children.push(Node {
            name: Box::default(),
            size,
            files,
            kind: Kind::Small,
            children: Box::default(),
        });
    }
    children.sort_unstable_by_key(|child| std::cmp::Reverse(child.size));
    children.into_boxed_slice()
}

/// Whether `id` has not been seen before.
fn first(seen: &Mutex<HashSet<u64>>, id: u64) -> bool {
    seen.lock().is_ok_and(|mut seen| seen.insert(id))
}

fn allocated(meta: &fs::Metadata) -> u64 {
    meta.blocks() * 512
}

#[cfg(target_os = "macos")]
fn skipped(path: &Path, meta: &fs::Metadata) -> bool {
    use std::os::macos::fs::MetadataExt as _;
    /// The folder's contents live in iCloud: listing it would download them.
    const SF_DATALESS: u32 = 0x4000_0000;
    // `/System/Volumes/Data` mirrors `/Users`, `/Applications` and the rest under the same
    // device id, so walking it from `/` would count everything twice.
    path == Path::new("/System/Volumes") || meta.st_flags() & SF_DATALESS != 0
}

// shortcut: bind mounts of the same filesystem count twice, and btrfs subvolumes are skipped as
// foreign devices; read /proc/self/mountinfo if either turns out to matter.
#[cfg(not(target_os = "macos"))]
fn skipped(_: &Path, _: &fs::Metadata) -> bool {
    false
}

/// The id that a file shares with its APFS clones, if it has any.
#[cfg(target_os = "macos")]
fn clone_id(path: &Path) -> Option<u64> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    #[derive(Default)]
    #[repr(C, packed(4))]
    struct Reply {
        length: u32,
        id: u64,
        copies: u32,
    }
    const NO_FOLLOW: u32 = 0x1;
    const EXTENDED: u32 = 0x20;
    const CLONE_COUNT: u32 = 0x1000;
    let path = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut wanted = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: 0,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        // With `EXTENDED` this field holds the clone attributes.
        forkattr: libc::ATTR_CMNEXT_CLONEID | CLONE_COUNT,
    };
    let mut reply = Reply::default();
    // SAFETY: `path` is NUL-terminated, `wanted` is a valid request, and the kernel writes at most
    // `size_of::<Reply>()` bytes into `reply`, which is valid for any bit pattern.
    let status = unsafe {
        libc::getattrlist(
            path.as_ptr(),
            (&raw mut wanted).cast(),
            (&raw mut reply).cast(),
            size_of::<Reply>(),
            NO_FOLLOW | EXTENDED,
        )
    };
    let complete = status == 0 && reply.length as usize == size_of::<Reply>();
    (complete && reply.copies > 1).then_some(reply.id)
}

// shortcut: btrfs and XFS reflinks count once per copy; FIEMAP would tell them apart.
#[cfg(not(target_os = "macos"))]
fn clone_id(_: &Path) -> Option<u64> {
    None
}

pub struct Volume {
    pub name: String,
    pub path: PathBuf,
    pub total: u64,
    pub free: u64,
}

/// The mounted disks, the system disk first.
pub fn volumes() -> Vec<Volume> {
    mounts()
        .into_iter()
        .filter_map(|(name, path)| {
            let stat = rustix::fs::statvfs(&path).ok()?;
            Some(Volume {
                name,
                total: stat.f_blocks * stat.f_frsize,
                free: stat.f_bavail * stat.f_frsize,
                path,
            })
        })
        .filter(|volume| volume.total > 0)
        .collect()
}

#[cfg(target_os = "macos")]
fn mounts() -> Vec<(String, PathBuf)> {
    let root = Path::new("/");
    let mut mounts = vec![("Macintosh HD".to_string(), root.to_path_buf())];
    for entry in fs::read_dir("/Volumes").into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // The system disk appears here as a symlink to `/`.
        if fs::read_link(entry.path()).is_ok_and(|target| target == root) {
            mounts[0].0 = name;
        } else {
            mounts.push((name, entry.path()));
        }
    }
    mounts
}

#[cfg(not(target_os = "macos"))]
fn mounts() -> Vec<(String, PathBuf)> {
    parse_mounts(&fs::read_to_string("/proc/self/mounts").unwrap_or_default())
}

/// Real disks from `/proc/self/mounts`, one mount point per device, `/` first.
#[cfg(any(test, not(target_os = "macos")))]
fn parse_mounts(table: &str) -> Vec<(String, PathBuf)> {
    let mut seen = HashSet::new();
    let mut mounts: Vec<_> = table
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(' ');
            let (device, path) = (fields.next()?, fields.next()?.replace("\\040", " "));
            let real = device.starts_with("/dev/") && !device.starts_with("/dev/loop");
            // Containers bind single files such as /etc/hosts from a real disk.
            (real && !path.starts_with("/etc/") && seen.insert(device))
                .then(|| (path.clone(), PathBuf::from(path)))
        })
        .collect();
    mounts.sort_by_key(|(_, path)| path.as_os_str().len());
    mounts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_each_byte_once_and_sorts_by_size() {
        let root = std::env::temp_dir().join(format!("dyskovery-scan-{}", std::process::id()));
        fs::create_dir_all(root.join("big/deep")).unwrap();
        fs::create_dir_all(root.join("crumbs")).unwrap();
        fs::write(root.join("big/deep/blob"), vec![1u8; 3 << 20]).unwrap();
        fs::write(root.join("medium"), vec![1u8; 1 << 20]).unwrap();
        fs::hard_link(root.join("big/deep/blob"), root.join("big/again")).unwrap();
        std::os::unix::fs::symlink("/", root.join("loop")).unwrap();
        for i in 0..5 {
            fs::write(root.join(format!("crumbs/{i}")), [1u8; 100]).unwrap();
        }
        let progress = Progress::default();
        let tree = scan(&root, &progress).unwrap();
        fs::remove_dir_all(&root).unwrap();

        assert!((4 << 20..5 << 20).contains(&tree.size), "{}", tree.size);
        assert_eq!(tree.files, 9);
        assert_eq!(progress.files.load(Relaxed), 9);
        assert_eq!(&*tree.children[0].name, OsStr::new("big"));
        assert_eq!(&*tree.children[1].name, OsStr::new("medium"));
        assert_eq!(tree.children[2].kind, Kind::Small);
        assert_eq!(tree.children[2].files, 6); // Five crumbs and the symlink.
        let sum: u64 = tree.children.iter().map(|child| child.size).sum();
        assert!(sum <= tree.size);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn clones_share_their_bytes() {
        let root = std::env::temp_dir().join(format!("dyskovery-clones-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("original"), vec![1u8; 1 << 20]).unwrap();
        // On APFS `fs::copy` clones.
        fs::copy(root.join("original"), root.join("clone")).unwrap();
        let tree = scan(&root, &Progress::default()).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert!((1 << 20..2 << 20).contains(&tree.size), "{}", tree.size);
    }

    #[test]
    fn small_folders_open_on_demand() {
        let root = std::env::temp_dir().join(format!("dyskovery-graft-{}", std::process::id()));
        fs::create_dir_all(root.join("outer/inner")).unwrap();
        fs::write(root.join("outer/inner/note"), vec![1u8; 200 << 10]).unwrap();
        let mut tree = scan(&root, &Progress::default()).unwrap();
        assert!(tree.children[0].collapsed());

        // The folder grows between the scan and the moment it is opened.
        fs::write(root.join("outer/late"), vec![1u8; 100 << 10]).unwrap();
        let fresh = scan(&root.join("outer"), &Progress::default()).unwrap();
        fs::remove_dir_all(&root).unwrap();
        let before = tree.size;
        tree.graft(&[0], fresh);
        assert_eq!(tree.children[0].children.len(), 2);
        assert_eq!(tree.files, 2);
        assert!(tree.size >= before + (100 << 10));
        assert!(tree.size >= tree.children[0].size);
    }

    #[test]
    fn a_folder_of_small_files_still_lists_them() {
        let files = (1..=3).map(|kb| Node {
            name: OsString::from(kb.to_string()).into(),
            size: kb << 10,
            files: 1,
            kind: Kind::File,
            children: Box::default(),
        });
        let kept = roll_up(files.collect(), 6 << 10);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0].size, 3 << 10);
    }

    #[test]
    fn mounts_keep_real_disks_once() {
        let table = "proc /proc proc rw 0 0\n/dev/sdb1 /media/My\\040Disk ext4 rw 0 0\n\
                     /dev/sda1 / ext4 rw 0 0\n/dev/sda1 /etc/hosts ext4 rw 0 0\n\
                     /dev/loop3 /snap/core squashfs ro 0 0\n";
        let paths: Vec<_> = parse_mounts(table)
            .into_iter()
            .map(|(_, path)| path)
            .collect();
        assert_eq!(paths, [PathBuf::from("/"), PathBuf::from("/media/My Disk")]);
    }
}
