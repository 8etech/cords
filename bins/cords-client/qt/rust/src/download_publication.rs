use anyhow::{Context as _, Result};
use std::{fs::File, io, io::Seek as _, path::Path};

pub(super) enum DownloadPublication {
    #[cfg(target_os = "linux")]
    Anonymous(File),
    Named(tempfile::NamedTempFile),
}

pub(super) fn private_file(directory: &Path) -> io::Result<(File, bool)> {
    #[cfg(target_os = "linux")]
    if Path::new("/proc/self/fd").is_dir() {
        use rustix::fs::{Mode, OFlags, open};
        use rustix::io::Errno;
        match open(
            directory,
            OFlags::TMPFILE | OFlags::RDWR | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        ) {
            Ok(fd) => return Ok((File::from(fd), true)),
            Err(Errno::OPNOTSUPP | Errno::INVAL | Errno::ISDIR | Errno::NOSYS) => {}
            Err(error) => return Err(error.into()),
        }
    }
    tempfile::tempfile_in(directory).map(|file| (file, false))
}

impl DownloadPublication {
    pub(super) fn prepare(mut private: File, linkable: bool, directory: &Path) -> Result<Self> {
        if linkable {
            #[cfg(target_os = "linux")]
            {
                private.sync_all()?;
                return Ok(Self::Anonymous(private));
            }
        }

        private.rewind()?;
        let mut staging = tempfile::Builder::new()
            .prefix(".cords-download-")
            .tempfile_in(directory)
            .context("Cannot prepare publication in the selected folder")?;
        io::copy(&mut private, staging.as_file_mut())?;
        staging.as_file().sync_all()?;
        Ok(Self::Named(staging))
    }

    pub(super) fn publish(self, destination: &Path) -> io::Result<()> {
        match self {
            #[cfg(target_os = "linux")]
            Self::Anonymous(file) => {
                use rustix::fs::{AtFlags, CWD, linkat};
                use std::os::fd::AsRawFd as _;
                // Following this procfs link publishes the open inode without
                // CAP_DAC_READ_SEARCH, a temporary name, or replacement.
                linkat(
                    CWD,
                    format!("/proc/self/fd/{}", file.as_raw_fd()),
                    CWD,
                    destination,
                    AtFlags::SYMLINK_FOLLOW,
                )?;
                Ok(())
            }
            Self::Named(file) => file
                .persist_noclobber(destination)
                .map(|_| ())
                .map_err(|error| error.error),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn anonymous_publication_keeps_complete_bytes_private_and_cannot_clobber() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("saved.txt");
        let (mut file, linkable) = private_file(directory.path())?;
        if !linkable {
            // The packaged Linux acceptance exercises the anonymous branch
            // explicitly on its filesystem.
            return Ok(());
        }
        file.write_all(b"verified synthetic payload")?;
        let staged = DownloadPublication::prepare(file, linkable, directory.path())?;
        assert_eq!(directory.path().read_dir()?.count(), 0);
        staged.publish(&target)?;
        assert_eq!(std::fs::read(&target)?, b"verified synthetic payload");
        assert_eq!(
            std::fs::metadata(&target)?.permissions().mode() & 0o777,
            0o600
        );

        let (mut retry, linkable) = private_file(directory.path())?;
        retry.write_all(b"different bytes")?;
        let retry = DownloadPublication::prepare(retry, linkable, directory.path())?;
        assert_eq!(
            retry.publish(&target).err().map(|error| error.kind()),
            Some(io::ErrorKind::AlreadyExists)
        );
        assert_eq!(std::fs::read(&target)?, b"verified synthetic payload");
        assert_eq!(directory.path().read_dir()?.count(), 1);
        Ok(())
    }
}
