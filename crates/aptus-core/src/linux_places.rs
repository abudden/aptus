//! What is mounted where on Linux, and where the user's own folders are.
//!
//! Both come from the text of files, which the front end reads.

use crate::linux_path;

/// What kind of thing a mounted drive is, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    /// Everything that is not on another drive.
    System,
    Disk,
    Removable,
    Network,
}

/// Something mounted at a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    pub path: String,
    /// The kind of file system, such as `ext4`.
    pub system: String,
}

/// Where desktops and their users mount drives.  Anything mounted elsewhere is
/// part of how the system works, and would only be clutter.
const DRIVE_FOLDERS: [&str; 3] = ["/media", "/run/media", "/mnt"];

/// File systems that can stop answering because something outside this computer
/// has.  Programs implement those starting with `fuse`, so they might too.
const NETWORK_SYSTEMS: [&str; 10] =
    ["nfs", "nfs4", "cifs", "smb3", "smbfs", "afs", "ceph", "9p", "davfs", "autofs"];

impl Mount {
    /// Whether reading it could take for ever, and changes are not reported.
    pub fn is_remote(&self) -> bool {
        // These two are programs for disks in this computer.
        let is_local_disk = matches!(self.system.as_str(), "fuseblk" | "fuse.ntfs-3g");
        NETWORK_SYSTEMS.contains(&self.system.as_str())
            || (self.system.starts_with("fuse") && (!is_local_disk))
    }

    /// What to show it as among the drives, or `None` to leave it out.
    pub fn kind(&self) -> Option<DriveKind> {
        let is_in = |folder: &str| is_inside(&self.path, folder);
        if self.path == "/" {
            Some(DriveKind::System)
        } else if self.system == "autofs" {
            // It only waits for the real drive, which is listed separately.
            None
        } else if self.is_remote() {
            // Others are tools, such as the one that shows documents to
            // confined programs.
            let is_share = NETWORK_SYSTEMS.contains(&self.system.as_str())
                || (self.system == "fuse.sshfs")
                || DRIVE_FOLDERS.iter().any(|folder| is_in(folder));
            is_share.then_some(DriveKind::Network)
        } else if is_in("/media") || is_in("/run/media") {
            Some(DriveKind::Removable)
        } else {
            is_in("/mnt").then_some(DriveKind::Disk)
        }
    }
}

/// Whether a path is somewhere inside a folder, but not the folder itself.
fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// Reads the contents of `/proc/self/mountinfo`.
pub fn mounts(text: &[u8]) -> Vec<Mount> {
    let mount = |line: &[u8]| {
        let mut fields = line.split(|byte| *byte == b' ');
        let path = linux_path::from_bytes(&without_escapes(fields.nth(4)?));
        // A variable number of other fields ends with a dash.
        fields.find(|field| *field == b"-")?;
        let system = String::from_utf8_lossy(fields.next()?).into_owned();
        Some(Mount { path, system })
    };
    let mut mounts: Vec<Mount> = text.split(|byte| *byte == b'\n').filter_map(mount).collect();
    // A later one at the same folder hides the earlier.
    let paths: Vec<String> = mounts.iter().map(|mount| mount.path.clone()).collect();
    let mut position = 0;
    mounts.retain(|mount| {
        position += 1;
        !paths[position..].contains(&mount.path)
    });
    mounts
}

/// Linux writes spaces and some other letters as `\` and three octal digits.
fn without_escapes(field: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(field.len());
    let mut rest = field;
    while let Some((first, after)) = rest.split_first() {
        let digits = after.get(..3).filter(|_| *first == b'\\');
        let code = digits
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(code) => {
                result.push(code);
                rest = &after[3..];
            }
            None => {
                result.push(*first);
                rest = after;
            }
        }
    }
    result
}

/// The mount that holds a path.
pub fn mount_of<'a>(path: &str, mounts: &'a [Mount]) -> Option<&'a Mount> {
    let holds = |mount: &&Mount| {
        (mount.path == "/") || (mount.path == path) || is_inside(path, &mount.path)
    };
    mounts.iter().filter(holds).max_by_key(|mount| mount.path.len())
}

/// Whether a path that does not exist is probably on a drive that is not
/// connected, rather than deleted.
pub fn is_on_missing_drive(path: &str, mounts: &[Mount]) -> bool {
    let is_drive_folder = |folder: &&str| is_inside(path, folder);
    let is_mounted = mount_of(path, mounts).is_some_and(|mount| mount.path != "/");
    DRIVE_FOLDERS.iter().any(is_drive_folder) && (!is_mounted)
}

/// One of the folders that every user has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserFolder {
    pub path: String,
    /// The name of its icon.
    pub icon: &'static str,
}

/// The user's own folders, from the contents of `user-dirs.dirs`, which each
/// desktop keeps.  The home folder comes first.
pub fn user_folders(text: &str, home: &str) -> Vec<UserFolder> {
    const KINDS: [(&str, &str); 6] = [
        ("XDG_DESKTOP_DIR", "user-desktop"),
        ("XDG_DOCUMENTS_DIR", "folder-documents"),
        ("XDG_DOWNLOAD_DIR", "folder-download"),
        ("XDG_MUSIC_DIR", "folder-music"),
        ("XDG_PICTURES_DIR", "folder-pictures"),
        ("XDG_VIDEOS_DIR", "folder-videos"),
    ];
    let path_of = |wanted: &str| {
        let value = text.lines().find_map(|line| {
            let (name, value) = line.trim().split_once('=')?;
            (name == wanted).then(|| value.trim().trim_matches('"'))
        })?;
        let path = value.replace("$HOME", home);
        let path = linux_path::resolve(&path, home, home)?;
        // A kind of folder that is turned off is set to the home folder.
        (path != home).then_some(path)
    };
    let others =
        KINDS.iter().filter_map(|(name, icon)| Some(UserFolder { path: path_of(name)?, icon }));
    std::iter::once(UserFolder { path: home.to_string(), icon: "user-home" })
        .chain(others)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: &[u8] = b"\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
23 22 0:21 / /proc rw - proc proc rw
24 22 8:1 / /boot/efi rw - vfat /dev/sda1 rw
25 22 7:1 / /snap/core/1 ro shared:5 - squashfs /dev/loop1 ro
30 22 8:17 / /media/me/USB\\040stick rw shared:9 master:2 - vfat /dev/sdb1 rw
31 22 0:50 / /mnt/share rw - cifs //server/share rw
32 22 0:51 / /home/me/far rw - fuse.sshfs me@far: rw
33 22 0:52 / /run/user/1000/doc rw - fuse.portal portal rw
34 22 8:33 / /mnt/old rw - ext4 /dev/sdc1 rw
35 22 8:34 / /mnt/old rw - fuseblk /dev/sdc2 rw
";

    #[test]
    fn drives_are_recognised() {
        let mounts = mounts(INFO);
        let drives: Vec<(&str, DriveKind)> =
            mounts.iter().filter_map(|mount| Some((mount.path.as_str(), mount.kind()?))).collect();
        assert_eq!(
            drives,
            [
                ("/", DriveKind::System),
                ("/media/me/USB stick", DriveKind::Removable),
                ("/mnt/share", DriveKind::Network),
                ("/home/me/far", DriveKind::Network),
                ("/mnt/old", DriveKind::Disk),
            ]
        );
    }

    #[test]
    fn paths_belong_to_the_nearest_mount() {
        let mounts = mounts(INFO);
        let mount = |path: &str| mount_of(path, &mounts).unwrap();
        assert_eq!(mount("/home/me/a").path, "/");
        assert_eq!(mount("/home/me/far/a").path, "/home/me/far");
        assert_eq!(mount("/home/me/farther").path, "/");
        assert!(mount("/mnt/share").is_remote() && (!mount("/mnt/old/a").is_remote()));
        assert!(is_on_missing_drive("/media/me/Other/a", &mounts));
        assert!(!is_on_missing_drive("/media/me/USB stick/a", &mounts));
        assert!(!is_on_missing_drive("/home/me/a", &mounts));
    }

    #[test]
    fn folders_of_the_user() {
        let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_MUSIC_DIR=\"$HOME/\"\n\
                    XDG_DOWNLOAD_DIR=\"/data/Downloads\"\n";
        let folders = user_folders(text, "/home/me");
        let paths: Vec<&str> = folders.iter().map(|folder| folder.path.as_str()).collect();
        assert_eq!(paths, ["/home/me", "/home/me/Desktop", "/data/Downloads"]);
        assert_eq!(folders[2].icon, "folder-download");
    }
}
