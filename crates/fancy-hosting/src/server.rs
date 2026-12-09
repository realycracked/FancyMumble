//! The official `mumble-server` (1.5), run as a child process.
//!
//! It is never downloaded or installed from here: the host installs it once
//! (Windows installer, or the distribution's `mumble-server` package) and
//! [`locate_server`] finds it. Starting is behind [`ServerLauncher`] so the
//! session logic can be tested without a real server.

use std::ffi::OsStr;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use crate::HostingError;

/// Executable names tried in each folder, without the platform suffix.
const EXE_NAMES: [&str; 3] = ["mumble-server", "murmurd", "murmur"];
/// How long a fresh server may take to listen.
const READY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a server gets to exit after SIGTERM before it is killed.
#[cfg(unix)]
const TERM_GRACE: Duration = Duration::from_secs(3);
/// `CREATE_NO_WINDOW`: no console window flashes up on Windows.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Find `mumble-server`: the user's configured path first, then `PATH`, then
/// the standard install locations. Only existing files are returned.
pub fn locate_server(configured: Option<&Path>) -> Option<PathBuf> {
    locate_with(
        configured,
        std::env::var_os("PATH").as_deref(),
        &standard_locations(),
        Path::is_file,
    )
}

/// [`locate_server`] with its inputs spelled out (for tests).
///
/// Relative `PATH` entries are skipped: they would resolve against whatever
/// the current directory happens to be.
pub fn locate_with(
    configured: Option<&Path>,
    path_var: Option<&OsStr>,
    standard: &[PathBuf],
    is_file: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if let Some(path) = configured {
        if is_file(path) {
            return Some(path.to_path_buf());
        }
        tracing::warn!(
            "configured mumble-server not found at {}; searching the usual places",
            path.display()
        );
    }
    let from_path = path_var
        .into_iter()
        .flat_map(std::env::split_paths)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| exe_file_names().map(move |name| dir.join(name)));
    from_path
        .chain(standard.iter().cloned())
        .find(|candidate| is_file(candidate))
}

fn exe_file_names() -> impl Iterator<Item = String> {
    EXE_NAMES
        .iter()
        .map(|name| format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// Where the official packages install the server.
pub fn standard_locations() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        // The 1.5 installer puts the server under `Mumble\server\`; older
        // layouts had it next to the client, or named `murmur.exe`.
        const RELATIVE: [&str; 4] = [
            r"Mumble\server\mumble-server.exe",
            r"Mumble\mumble-server.exe",
            r"Mumble\server\murmur.exe",
            r"Mumble\murmur.exe",
        ];
        let mut bases: Vec<PathBuf> = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"]
            .iter()
            .filter_map(|var| std::env::var_os(var).map(PathBuf::from))
            .collect();
        bases.push(PathBuf::from(r"C:\Program Files"));
        bases.dedup();
        bases
            .iter()
            .flat_map(|base| RELATIVE.iter().map(move |rel| base.join(rel)))
            .collect()
    }
    #[cfg(not(windows))]
    {
        [
            "/usr/bin/mumble-server",
            "/usr/sbin/murmurd",
            "/usr/bin/murmurd",
            "/usr/local/bin/mumble-server",
            "/usr/local/sbin/murmurd",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect()
    }
}

/// What a launch needs.
#[derive(Debug, Clone)]
pub struct LaunchSpec {
    /// The generated ini file.
    pub ini_path: PathBuf,
    /// Working directory: the ini's relative file names resolve against it.
    pub working_dir: PathBuf,
    /// Where the server's stdout and stderr go.
    pub output_log: PathBuf,
    /// The port the server will listen on (readiness check).
    pub port: u16,
}

/// Starts a server.
pub trait ServerLauncher: Send + Sync + std::fmt::Debug {
    /// Start the server and return once it accepts connections.
    fn launch(&self, spec: &LaunchSpec) -> Result<Box<dyn ServerProcess>, HostingError>;
}

/// A running server.
pub trait ServerProcess: Send + std::fmt::Debug {
    /// Whether the process is still alive.
    fn is_running(&mut self) -> bool;
    /// Stop the process and wait for it. Idempotent.
    fn stop(&mut self) -> io::Result<()>;
}

/// Launches the real `mumble-server`.
#[derive(Debug, Clone)]
pub struct MumbleServerLauncher {
    exe: PathBuf,
}

impl MumbleServerLauncher {
    /// A launcher for this executable (see [`locate_server`]).
    pub fn new(exe: PathBuf) -> Self {
        Self { exe }
    }

    /// The executable that will be run.
    pub fn exe(&self) -> &Path {
        &self.exe
    }
}

impl ServerLauncher for MumbleServerLauncher {
    fn launch(&self, spec: &LaunchSpec) -> Result<Box<dyn ServerProcess>, HostingError> {
        if port_accepts(spec.port) {
            return Err(HostingError::PortInUse(spec.port));
        }
        let io_err = |e: io::Error| HostingError::Io(e.to_string());
        let stdout = crate::fsutil::create_private(&spec.output_log).map_err(io_err)?;
        let stderr = stdout.try_clone().map_err(io_err)?;
        let mut command = Command::new(&self.exe);
        let _ = command
            .arg("-ini")
            .arg(&spec.ini_path)
            .current_dir(&spec.working_dir)
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr);
        // Unix: stay in the foreground, as our child. The Windows build has
        // no daemon mode, so the flag is only passed where it means something.
        #[cfg(unix)]
        {
            let _ = command.arg("-fg");
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = command.creation_flags(CREATE_NO_WINDOW);
        }
        let child = command
            .spawn()
            .map_err(|e| HostingError::ServerStartFailed(e.to_string()))?;
        tracing::info!(
            "mumble-server started (pid {}) from {}",
            child.id(),
            self.exe.display()
        );
        let mut process = RunningServer {
            child,
            stopped: false,
        };
        // On error `process` drops here, which kills the child.
        wait_until_listening(&mut process, spec.port, READY_TIMEOUT)?;
        Ok(Box::new(process))
    }
}

/// Whether something accepts TCP connections on `127.0.0.1:port`.
pub fn port_accepts(port: u16) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()
}

fn wait_until_listening(
    process: &mut RunningServer,
    port: u16,
    timeout: Duration,
) -> Result<(), HostingError> {
    let deadline = Instant::now() + timeout;
    loop {
        process.fail_if_exited()?;
        if port_accepts(port) {
            // A server that binds and then dies at once (unreadable
            // certificate, database error) is caught by this second look.
            thread::sleep(Duration::from_millis(200));
            return process.fail_if_exited();
        }
        if Instant::now() >= deadline {
            return Err(HostingError::ServerStartFailed(format!(
                "not listening on port {port} after {} s",
                timeout.as_secs()
            )));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// The real child process. Dropping it kills the process.
#[derive(Debug)]
pub struct RunningServer {
    child: Child,
    stopped: bool,
}

impl RunningServer {
    fn fail_if_exited(&mut self) -> Result<(), HostingError> {
        match self.child.try_wait() {
            Ok(Some(status)) => {
                self.stopped = true;
                Err(HostingError::ServerExited(status.code()))
            }
            Ok(None) => Ok(()),
            Err(e) => Err(HostingError::Io(e.to_string())),
        }
    }
}

impl ServerProcess for RunningServer {
    fn is_running(&mut self) -> bool {
        !self.stopped && matches!(self.child.try_wait(), Ok(None))
    }

    fn stop(&mut self) -> io::Result<()> {
        if self.stopped {
            return Ok(());
        }
        self.stopped = true;
        if self.child.try_wait()?.is_some() {
            return Ok(());
        }
        // Unix: ask politely first, so the server closes its database.
        #[cfg(unix)]
        if terminate(&self.child).is_ok() && wait_timeout(&mut self.child, TERM_GRACE)?.is_some() {
            tracing::info!("mumble-server stopped");
            return Ok(());
        }
        if let Err(e) = self.child.kill() {
            // InvalidInput: it exited in the meantime.
            if e.kind() != io::ErrorKind::InvalidInput {
                return Err(e);
            }
        }
        let _status = self.child.wait()?;
        tracing::info!("mumble-server killed");
        Ok(())
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        if !self.stopped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// SIGTERM through the system `kill` command, called by absolute path (no
/// `PATH` lookup). Sending it directly would need `unsafe` (denied here) or a
/// syscall crate; this needs neither, and a missing `kill` only means the
/// caller falls back to `Child::kill`.
#[cfg(unix)]
fn terminate(child: &Child) -> io::Result<()> {
    let kill = ["/bin/kill", "/usr/bin/kill"]
        .into_iter()
        .map(Path::new)
        .find(|p| p.is_file())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no kill command"))?;
    let status = Command::new(kill)
        .args(["-s", "TERM", &child.id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other("kill -s TERM failed"))
    }
}

#[cfg(unix)]
fn wait_timeout(
    child: &mut Child,
    timeout: Duration,
) -> io::Result<Option<std::process::ExitStatus>> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::OsString;

    fn exe(name: &str) -> String {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    }

    fn abs(parts: &[&str]) -> PathBuf {
        let mut p = std::env::temp_dir();
        for part in parts {
            p.push(part);
        }
        p
    }

    #[test]
    fn configured_path_wins() {
        let configured = abs(&["custom", &exe("my-server")]);
        let in_path = abs(&["bin", &exe("mumble-server")]);
        let existing: HashSet<PathBuf> = [configured.clone(), in_path.clone()].into();
        let path_var = std::env::join_paths([abs(&["bin"])]).unwrap();
        let found = locate_with(Some(&configured), Some(&path_var), &[], |p| {
            existing.contains(p)
        });
        assert_eq!(found, Some(configured));
    }

    #[test]
    fn missing_configured_path_falls_back_to_path_then_standard() {
        let standard = abs(&["standard", &exe("mumble-server")]);
        let in_path = abs(&["bin2", &exe("murmurd")]);
        let path_var: OsString = std::env::join_paths([abs(&["bin1"]), abs(&["bin2"])]).unwrap();
        let mut existing: HashSet<PathBuf> = [standard.clone(), in_path.clone()].into();
        let configured = abs(&["absent", &exe("mumble-server")]);
        let found = locate_with(
            Some(&configured),
            Some(&path_var),
            std::slice::from_ref(&standard),
            |p| existing.contains(p),
        );
        assert_eq!(found, Some(in_path.clone()));

        let _ = existing.remove(&in_path);
        let found = locate_with(
            None,
            Some(&path_var),
            std::slice::from_ref(&standard),
            |p| existing.contains(p),
        );
        assert_eq!(found, Some(standard));
    }

    #[test]
    fn nothing_found() {
        assert_eq!(locate_with(None, None, &[], |_| true), None);
        let standard = vec![abs(&["nope"])];
        assert_eq!(locate_with(None, None, &standard, |_| false), None);
    }

    #[test]
    fn relative_path_entries_are_ignored() {
        let path_var = std::env::join_paths([PathBuf::from("relative-dir")]).unwrap();
        let found = locate_with(None, Some(&path_var), &[], |_| true);
        assert_eq!(found, None);
    }

    #[test]
    fn standard_locations_are_absolute() {
        let locations = standard_locations();
        assert!(!locations.is_empty());
        assert!(locations.iter().all(|p| p.is_absolute()));
    }

    #[cfg(unix)]
    fn spec(dir: &Path, port: u16) -> LaunchSpec {
        LaunchSpec {
            ini_path: dir.join("x.ini"),
            working_dir: dir.to_path_buf(),
            output_log: dir.join("out.log"),
            port,
        }
    }

    #[cfg(unix)]
    fn free_port() -> u16 {
        std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    /// A program that exits at once is reported as such.
    #[cfg(unix)]
    #[test]
    fn exiting_program_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = MumbleServerLauncher::new(PathBuf::from("/bin/false"));
        let err = launcher.launch(&spec(dir.path(), free_port())).unwrap_err();
        assert_eq!(err.code(), "server_exited");
    }

    #[cfg(unix)]
    #[test]
    fn missing_program_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = MumbleServerLauncher::new(dir.path().join("absent"));
        let err = launcher.launch(&spec(dir.path(), free_port())).unwrap_err();
        assert_eq!(err.code(), "server_start_failed");
    }

    #[cfg(unix)]
    #[test]
    fn busy_port_is_reported_before_spawning() {
        let dir = tempfile::tempdir().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let launcher = MumbleServerLauncher::new(PathBuf::from("/bin/false"));
        let err = launcher.launch(&spec(dir.path(), port)).unwrap_err();
        assert_eq!(err, HostingError::PortInUse(port));
        assert!(!dir.path().join("out.log").exists());
    }

    /// Stop sends SIGTERM and waits; a second stop is a no-op.
    #[cfg(unix)]
    #[test]
    fn stop_terminates_and_is_idempotent() {
        let child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let mut server = RunningServer {
            child,
            stopped: false,
        };
        assert!(server.is_running());
        server.stop().unwrap();
        assert!(!server.is_running());
        server.stop().unwrap();
    }
}
