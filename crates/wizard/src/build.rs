//! The build, off the window's thread: the same three calls `placewright-cli build`
//! makes (check the runtimes, bake the packs, write the outputs), each step said as
//! a line of the log, and the packager's report at the end.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::thread::JoinHandle;

use placewright_pack::image::Effort;
use placewright_packager::outputs::{self, Runtimes};
use placewright_packager::{Progress, Project};

/// The build id the runtimes and the packs must be: this program's, as it is the
/// command's.
pub use placewright_roles::BUILD_ID;

/// What a build that finished made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Where the outputs are.
    pub out: PathBuf,
    /// The game's build id, which every pack of this build carries.
    pub build: String,
    /// The packager's report: a line for each reference nothing stands for, each
    /// output made and each skipped, as the command prints them.
    pub lines: Vec<String>,
    /// How many files and folders were made: none when every output was skipped.
    pub made: usize,
    /// How many outputs, or parts of them, were skipped.
    pub skipped: usize,
}

/// Builds a project's outputs into `out` from the runtimes, saying each step to
/// `say`, its packs compressed with the given effort. The whole build, on whatever
/// thread calls it.
pub fn run(
    project: &Project,
    runtimes: &Runtimes,
    out: &Path,
    effort: Effort,
    say: &mut dyn FnMut(String),
) -> Result<Report, String> {
    runtimes.check(BUILD_ID)?;
    let mut told = |progress: Progress<'_>| say(progress.to_string());
    let built = placewright_packager::build_for(project, BUILD_ID, effort, out, &mut told)?;
    say(format!("writing the outputs to {}", out.display()));
    let written = outputs::write_with(project, &built, runtimes, out, say)?;
    Ok(Report {
        out: out.to_owned(),
        build: built.game.index.build.clone(),
        lines: outputs::report(&built, &written),
        made: written.made.len(),
        skipped: written.skipped.len(),
    })
}

/// The script that fills the runtimes folder, if this program was built from a source
/// checkout that is still on this machine. A release's program was built elsewhere,
/// and has none.
fn fill_script() -> Option<PathBuf> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fill-runtimes.sh");
    script.is_file().then_some(script)
}

/// The target folder whose release builds the script fills `runtimes` from, if
/// `runtimes` is that folder: `<target>/release/runtimes`, beside this program.
fn filled_from(runtimes: &Path) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let release = program.parent()?;
    let ours = runtimes == Runtimes::beside(&program).folder;
    (ours && release.file_name()? == "release").then(|| release.parent().map(Path::to_owned))?
}

/// In a source checkout, builds the runtimes again from the source as it is now, so
/// that they are never older than it: cargo builds only what has changed. The Linux
/// runtimes and the browser client's files, which take much longer, are made again
/// only when the folder holds them and they are of another build. Elsewhere, and for
/// a runtimes folder that was chosen, it does nothing.
pub fn refresh_runtimes(runtimes: &Runtimes, say: &mut dyn FnMut(String)) -> Result<(), String> {
    let (Some(script), Some(target)) = (fill_script(), filled_from(&runtimes.folder)) else {
        return Ok(());
    };
    // Git's shell on Windows takes paths with either slash, and cargo does; its tools
    // are surer of this one.
    let slashes = |path: &Path| path.to_string_lossy().replace('\\', "/");
    let mut command = Command::new(bash());
    command
        .arg(slashes(&script))
        .env("CARGO_TARGET_DIR", slashes(&target));
    if runtimes.check(BUILD_ID).is_err() {
        if runtimes.folder.join(outputs::LINUX).is_dir() {
            command.arg("--linux");
        }
        if runtimes.folder.join(outputs::WEB).is_dir() {
            command.arg("--web");
        }
    }
    say("building the runtimes from this source checkout: scripts/fill-runtimes.sh".to_owned());
    let failed = |why: String| format!("the runtimes could not be built again: {why}");
    let mut child = quiet(&mut command)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| failed(format!("cannot run bash: {error}")))?;
    // Both of its outputs, a line at a time, as they come.
    let (send, lines) = channel();
    let mut readers = Vec::new();
    let outputs: [Option<Box<dyn Read + Send>>; 2] = [
        child.stdout.take().map(|out| Box::new(out) as _),
        child.stderr.take().map(|out| Box::new(out) as _),
    ];
    for output in outputs.into_iter().flatten() {
        let send = send.clone();
        readers.push(std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let _ = send.send(line);
            }
        }));
    }
    drop(send);
    let mut last = String::new();
    for line in lines {
        let line = line.trim_end();
        if !line.is_empty() {
            last = line.to_owned();
            say(format!("runtimes: {line}"));
        }
    }
    for reader in readers {
        let _ = reader.join();
    }
    let status = child.wait().map_err(|error| failed(error.to_string()))?;
    if !status.success() {
        return Err(failed(format!("{status}: {last}")));
    }
    runtimes.check(BUILD_ID).map_err(|why| {
        format!(
            "{why}. This program is older than the source it was built from: build it \
             again, as with cargo run --release -p placewright-wizard"
        )
    })
}

/// The shell that runs the script. On Windows it is Git's, found from `git` itself:
/// the `bash` of the PATH may be the one that starts Linux.
fn bash() -> PathBuf {
    if cfg!(windows) {
        let git = quiet(Command::new("git").arg("--exec-path")).output();
        let core = git.map(|said| PathBuf::from(String::from_utf8_lossy(&said.stdout).trim()));
        // `<Git>/mingw64/libexec/git-core`.
        let root = core
            .as_deref()
            .ok()
            .and_then(|core| core.ancestors().nth(3));
        if let Some(bash) = root.map(|root| root.join("bin").join("bash.exe")) {
            if bash.is_file() {
                return bash;
            }
        }
    }
    PathBuf::from("bash")
}

/// Has a command open no console window of its own, which a window program's would.
fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// What the build thread sends.
enum Message {
    Line(String),
    Done(Box<Result<Report, String>>),
}

/// A build running on a thread of its own.
pub struct Running {
    messages: Receiver<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Running {
    /// Starts building `project` on a new thread.
    pub fn start(project: Project, runtimes: PathBuf, out: PathBuf, effort: Effort) -> Running {
        let (send, messages) = channel();
        let thread = std::thread::Builder::new()
            .name("build".to_owned())
            .spawn(move || {
                let lines = send.clone();
                let runtimes = Runtimes { folder: runtimes };
                let mut say = |line| {
                    let _ = lines.send(Message::Line(line));
                };
                let result = refresh_runtimes(&runtimes, &mut say)
                    .and_then(|()| run(&project, &runtimes, &out, effort, &mut say));
                let _ = send.send(Message::Done(Box::new(result)));
            })
            .expect("a thread can be started");
        Running {
            messages,
            thread: Some(thread),
        }
    }

    /// The lines said since the last call, and the result if the build is over.
    pub fn poll(&mut self) -> (Vec<String>, Option<Result<Report, String>>) {
        let mut lines = Vec::new();
        loop {
            match self.messages.try_recv() {
                Ok(Message::Line(line)) => lines.push(line),
                Ok(Message::Done(result)) => {
                    self.join();
                    return (lines, Some(*result));
                }
                Err(TryRecvError::Empty) => return (lines, None),
                Err(TryRecvError::Disconnected) => {
                    // The thread ended with no result: it panicked.
                    self.join();
                    return (
                        lines,
                        Some(Err("the build stopped with no result".to_owned())),
                    );
                }
            }
        }
    }

    fn join(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
