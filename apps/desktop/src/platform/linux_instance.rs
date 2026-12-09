//! Single instance on Linux: an exclusive `flock` on `nexpanel.lock` decides who is first, a
//! Unix socket `nexpanel.sock` next to it carries the "open your panel" request of a later
//! start. Both live in `$XDG_RUNTIME_DIR` (per user, cleaned at logout) or, without it, in a
//! private `0700` directory under the temp dir. The kernel drops the lock when the process
//! dies, so a crash never leaves a stale lock; a stale socket file is replaced.
use super::SingleInstance;
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    time::Duration,
};

const LOCK_NAME: &str = "nexpanel.lock";
const SOCKET_NAME: &str = "nexpanel.sock";
/// A second start that finds the lock taken may be a hair earlier than the first one's
/// `bind`; it retries the connection this often, this far apart.
const CONNECT_ATTEMPTS: u32 = 20;
const CONNECT_PAUSE: Duration = Duration::from_millis(50);

/// Holds the lock and the listening socket for as long as the app runs.
pub struct Instance {
    /// Never read: closing the file releases the lock.
    _lock: File,
    listener: UnixListener,
    socket: PathBuf,
}

impl SingleInstance for Instance {
    /// With `signal_open` a second instance asks the running one to open its panel;
    /// without it (autostart `--background`) it exits silently.
    fn acquire(signal_open: bool) -> Result<Option<Self>, Box<dyn std::error::Error>> {
        Ok(Self::acquire_in(&runtime_dir()?, signal_open)?)
    }
    fn open_requested(&self) -> bool {
        let mut requested = false;
        loop {
            match self.listener.accept() {
                Ok(_) => requested = true,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                // `WouldBlock` (nothing pending) or a broken listener: nothing more to read.
                Err(_) => return requested,
            }
        }
    }
}

impl Instance {
    /// `acquire` with an explicit directory (tests use a temporary one).
    fn acquire_in(dir: &Path, signal_open: bool) -> io::Result<Option<Self>> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(dir.join(LOCK_NAME))?;
        let socket = dir.join(SOCKET_NAME);
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                if signal_open {
                    signal(&socket);
                }
                return Ok(None);
            }
            Err(TryLockError::Error(e)) => return Err(e),
        }
        // The lock is ours, so a socket file can only be left over from a crash.
        match std::fs::remove_file(&socket) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let listener = UnixListener::bind(&socket)?;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok(Some(Self {
            _lock: lock,
            listener,
            socket,
        }))
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // Still under the lock (fields drop after this): nobody else can own this path yet.
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Tells the running instance to open its panel. Best effort: a failure only means the user
/// has to open it themselves.
fn signal(socket: &Path) {
    for attempt in 0..CONNECT_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(CONNECT_PAUSE);
        }
        if let Ok(mut stream) = UnixStream::connect(socket) {
            let _ = stream.write_all(b"open\n");
            return;
        }
    }
}

/// `$XDG_RUNTIME_DIR`, else a private directory under the temp dir.
fn runtime_dir() -> io::Result<PathBuf> {
    if let Some(dir) = crate::config::xdg_runtime_dir(std::env::var_os("XDG_RUNTIME_DIR")) {
        return Ok(dir);
    }
    // SAFETY: `getuid` takes no arguments and cannot fail.
    let uid = unsafe { libc::getuid() };
    private_dir(&std::env::temp_dir().join(format!("nexpanel-{uid}")), uid)
}

/// Creates `dir` with mode `0700` (or accepts an existing one) and checks that it is a real
/// directory of this user nobody else can write to: the temp dir is shared, so a stranger
/// must not be able to plant the lock or the socket.
fn private_dir(dir: &Path, uid: u32) -> io::Result<PathBuf> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} ist kein privates Verzeichnis", dir.display()),
        ));
    }
    Ok(dir.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
    };

    const DIR_ENV: &str = "NEXPANEL_TEST_INSTANCE_DIR";

    #[test]
    fn second_instance_is_refused_and_asks_the_first_to_open() {
        let dir = tempfile::tempdir().unwrap();
        let first = Instance::acquire_in(dir.path(), false).unwrap().unwrap();
        assert!(!first.open_requested());

        assert!(Instance::acquire_in(dir.path(), true).unwrap().is_none());
        assert!(first.open_requested(), "the request arrived");
        assert!(!first.open_requested(), "and is consumed");

        // A background start (autostart) stays silent.
        assert!(Instance::acquire_in(dir.path(), false).unwrap().is_none());
        assert!(!first.open_requested());

        // Several requests before the next poll count once.
        assert!(Instance::acquire_in(dir.path(), true).unwrap().is_none());
        assert!(Instance::acquire_in(dir.path(), true).unwrap().is_none());
        assert!(first.open_requested());
        assert!(!first.open_requested());
    }

    #[test]
    fn lock_is_free_again_after_the_first_instance_ends() {
        let dir = tempfile::tempdir().unwrap();
        let first = Instance::acquire_in(dir.path(), false).unwrap().unwrap();
        let socket = dir.path().join(SOCKET_NAME);
        assert!(socket.exists());
        drop(first);
        assert!(!socket.exists(), "the socket is removed on exit");
        assert!(Instance::acquire_in(dir.path(), false).unwrap().is_some());
    }

    #[test]
    fn stale_socket_file_of_a_crashed_instance_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        drop(UnixListener::bind(dir.path().join(SOCKET_NAME)).unwrap());
        assert!(dir.path().join(SOCKET_NAME).exists(), "left behind");
        let instance = Instance::acquire_in(dir.path(), false).unwrap().unwrap();
        assert!(Instance::acquire_in(dir.path(), true).unwrap().is_none());
        assert!(instance.open_requested());
    }

    #[test]
    fn private_dir_is_created_with_mode_0700_and_reused() {
        let base = tempfile::tempdir().unwrap();
        let dir = base.path().join("nexpanel-test");
        // SAFETY: `getuid` takes no arguments and cannot fail.
        let uid = unsafe { libc::getuid() };
        assert_eq!(private_dir(&dir, uid).unwrap(), dir);
        assert_eq!(std::fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        assert_eq!(
            private_dir(&dir, uid).unwrap(),
            dir,
            "second call accepts it"
        );
    }

    #[test]
    fn private_dir_rejects_foreign_owner_loose_mode_and_non_directories() {
        let base = tempfile::tempdir().unwrap();
        // SAFETY: `getuid` takes no arguments and cannot fail.
        let uid = unsafe { libc::getuid() };

        let dir = base.path().join("loose");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = private_dir(&dir, uid).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);

        let owned = base.path().join("owned");
        std::fs::create_dir(&owned).unwrap();
        std::fs::set_permissions(&owned, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            private_dir(&owned, uid.wrapping_add(1)).is_err(),
            "other owner"
        );

        let file = base.path().join("file");
        std::fs::write(&file, b"").unwrap();
        assert!(private_dir(&file, uid).is_err(), "not a directory");

        let link = base.path().join("link");
        std::os::unix::fs::symlink(&owned, &link).unwrap();
        assert!(private_dir(&link, uid).is_err(), "symlink");
    }

    /// Runs in a child process (see the test below); a plain run of the suite does nothing.
    #[test]
    fn holder_process() {
        let Some(dir) = std::env::var_os(DIR_ENV) else {
            return;
        };
        let instance = Instance::acquire_in(Path::new(&dir), false)
            .unwrap()
            .expect("the child is the first instance");
        println!("READY");
        io::stdout().flush().unwrap();
        for _ in 0..500 {
            if instance.open_requested() {
                println!("OPENED");
                io::stdout().flush().unwrap();
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn another_process_holds_the_lock_and_is_asked_to_open() {
        let dir = tempfile::tempdir().unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::linux_instance::tests::holder_process",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(DIR_ENV, dir.path())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut wait_for = |marker: &str| {
            lines
                .by_ref()
                .map_while(Result::ok)
                // libtest prefixes the first output line with "test <name> ... ".
                .any(|line| line.trim().ends_with(marker))
        };
        assert!(wait_for("READY"), "child did not become the first instance");

        assert!(Instance::acquire_in(dir.path(), true).unwrap().is_none());
        assert!(wait_for("OPENED"), "child did not see the open request");
        assert!(child.wait().unwrap().success());
        // The child's lock died with it.
        assert!(Instance::acquire_in(dir.path(), false).unwrap().is_some());
    }
}
