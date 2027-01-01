//! The build, off the window's thread: the same three calls `placewright-cli build`
//! makes (check the runtimes, bake the packs, write the outputs), each step said as
//! a line of the log and as how far the build is, and the packager's report at the end,
//! which is written to the output folder too.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use placewright_pack::image::Effort;
use placewright_packager::assets::Status;
use placewright_packager::outputs::{self, Runtimes, Writing};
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
    /// Each file and folder made, with what it is: none when every output was skipped.
    pub made: Vec<(PathBuf, String)>,
    /// Each output, or part of one, that was skipped, with why.
    pub skipped: Vec<String>,
    /// How many assets the places name have no file, and so are not in the game.
    pub missing: usize,
}

impl Report {
    /// The report's lines that are of nothing made or skipped: the assets, the unions
    /// drawn as their boxes and what was made ready.
    pub fn notes(&self) -> &[String] {
        let outputs = self.made.len() + self.skipped.len();
        &self.lines[..self.lines.len().saturating_sub(outputs)]
    }

    /// How the build went, in a line.
    pub fn headline(&self) -> String {
        format!(
            "{} made, {} skipped, {} {} missing",
            self.made.len(),
            self.skipped.len(),
            self.missing,
            crate::state::plural(self.missing, "asset", "assets"),
        )
    }
}

/// A stage of a build, and about how much of the whole build is done, from 0 to 1. The
/// runtimes are not counted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    /// Cargo builds the runtimes, in a source checkout; how far it is cannot be told.
    Runtimes,
    /// The places and assets are baked into packs.
    Game(f32),
    /// The outputs are written and zipped.
    Outputs(f32),
}

/// How much of a build is the game's packs, the rest being its outputs: where an earlier
/// build kept the images and meshes it made ready, and where none did.
const GAME_SHARE: (f32, f32) = (0.4, 0.9);

impl Stage {
    /// How much of the build is done, if that can be told.
    fn done(self) -> Option<f32> {
        match self {
            Stage::Runtimes => None,
            Stage::Game(done) | Stage::Outputs(done) => Some(done),
        }
    }
}

/// What a build says as it goes.
#[derive(Clone, Debug)]
pub enum Said {
    /// What it is at, and what it does now, in words.
    At(Stage, String),
    /// A line of its log.
    Line(String),
    /// The build number it has, as Google Play has the one it was to have.
    Number(u32),
}

/// Builds a project's outputs into `out` from the runtimes, saying each step to
/// `say`, its packs compressed with the given effort. The whole build, on whatever
/// thread calls it.
pub fn run(
    project: &Project,
    runtimes: &Runtimes,
    out: &Path,
    effort: Effort,
    say: &mut dyn FnMut(Said),
) -> Result<Report, String> {
    runtimes.check(BUILD_ID)?;
    let game = match out.join(placewright_packager::bake::FOLDER).is_dir() {
        true => GAME_SHARE.0,
        false => GAME_SHARE.1,
    };
    // The packager reads the assets folder before its first step, which takes a while for
    // a large game.
    let doing = "reading the project's assets folder".to_owned();
    say(Said::At(Stage::Game(0.0), doing));
    let mut told = |progress: Progress<'_>| {
        let mut doing = progress.what.to_owned();
        if progress.is_begun() {
            say(Said::Line(progress.to_string()));
        } else {
            let (part, parts) = progress.part;
            doing.push_str(&format!(": {part} of {parts}"));
        }
        say(Said::At(Stage::Game(game * progress.done), doing));
    };
    let built = placewright_packager::build_for(project, BUILD_ID, effort, out, &mut told)?;
    let doing = format!("writing the outputs to {}", out.display());
    say(Said::Line(doing.clone()));
    say(Said::At(Stage::Outputs(game), doing));
    let mut told = |writing: Writing<'_>| {
        say(Said::Line(writing.what.to_owned()));
        say(Said::At(
            Stage::Outputs(game + (1.0 - game) * writing.done),
            writing.what.to_owned(),
        ));
    };
    let written = outputs::write_with(project, &built, runtimes, out, &mut told)?;
    let missing_status = |status: &Status| matches!(status, Status::Missing | Status::NoFile(_));
    let missing = built.assets.iter();
    let missing = missing.filter(|asset| missing_status(&asset.status) && !asset.is_sale_icon());
    Ok(Report {
        out: out.to_owned(),
        build: built.game.index.build.clone(),
        lines: outputs::report(&built, &written),
        missing: missing.count(),
        made: written.made,
        skipped: written.skipped,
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
/// that they are never older than it: cargo builds only what has changed. The Linux and
/// Android runtimes and the browser client's files, which take much longer, are made again
/// only when the folder holds them and they are of another build. Elsewhere, and for
/// a runtimes folder that was chosen, it does nothing.
pub fn refresh_runtimes(runtimes: &Runtimes, say: &mut dyn FnMut(Said)) -> Result<(), String> {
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
        if runtimes.folder.join(outputs::ANDROID).is_dir() {
            command.arg("--android");
        }
    }
    let doing = "building the runtimes from this source checkout: scripts/fill-runtimes.sh";
    say(Said::Line(doing.to_owned()));
    say(Said::At(Stage::Runtimes, doing.to_owned()));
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
            say(Said::Line(format!("runtimes: {line}")));
            say(Said::At(Stage::Runtimes, line.trim_start().to_owned()));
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
    Said(Said),
    Done(Box<Result<Report, String>>),
}

/// How a build ended.
#[derive(Clone, Debug)]
pub struct Ended {
    /// What it made, or why it failed.
    pub result: Result<Report, String>,
    /// The report's file in the output folder, or why it could not be written.
    pub file: Result<PathBuf, String>,
    /// How long it took.
    pub took: Duration,
}

/// The report's file, in the output folder.
pub const REPORT_FILE: &str = "build-report.txt";

/// Writes how a build of the game `name` into `out` ended to [`REPORT_FILE`] there: the
/// report, or why it failed and all it said.
fn write_report(
    name: &str,
    out: &Path,
    result: &Result<Report, String>,
    log: &[String],
) -> Result<PathBuf, String> {
    let folder = out.display();
    let text = match result {
        Ok(report) => format!(
            "{name}: build report\n\n{}\nBuild {}\nOutput folder: {folder}\n\n{}\n",
            report.headline(),
            report.build,
            report.lines.join("\n"),
        ),
        Err(why) => format!(
            "{name}: the build failed\n\n{why}\n\nOutput folder: {folder}\n\n\
             What the build said:\n{}\n",
            log.join("\n"),
        ),
    };
    let file = out.join(REPORT_FILE);
    std::fs::create_dir_all(out)
        .and_then(|()| std::fs::write(&file, text))
        .map_err(|error| format!("cannot write `{}`: {error}", file.display()))?;
    Ok(file)
}

/// How far a running build is, for the window.
pub struct Track {
    started: Instant,
    stage: Option<Stage>,
    refreshed: bool,
    doing: String,
    done: f32,
    /// When the first stage whose length is known began.
    measured: Option<Instant>,
    /// When the time left was last worked out, and what it then was.
    left: Option<(Instant, Duration)>,
}

impl Track {
    fn new() -> Track {
        Track {
            started: Instant::now(),
            stage: None,
            refreshed: false,
            doing: String::new(),
            done: 0.0,
            measured: None,
            left: None,
        }
    }

    /// Takes what the build is at now.
    fn at(&mut self, stage: Stage, doing: String) {
        self.stage = Some(stage);
        self.doing = doing;
        self.refreshed |= matches!(stage, Stage::Runtimes);
        let Some(done) = stage.done() else {
            return;
        };
        let now = Instant::now();
        let began = *self.measured.get_or_insert(now);
        if done > self.done {
            self.done = done;
            self.left = time_left(now - began, done).map(|left| (now, left));
        }
    }

    /// The stage the build is at, once it has said one.
    pub fn stage(&self) -> Option<Stage> {
        self.stage
    }

    /// Whether this build builds the runtimes first.
    pub fn refreshed_runtimes(&self) -> bool {
        self.refreshed
    }

    /// What is being done now, in the build's words.
    pub fn doing(&self) -> &str {
        &self.doing
    }

    /// How much of the build is done, from 0 to 1, which never falls; `None` while that
    /// cannot be told, as when cargo builds the runtimes.
    pub fn done(&self) -> Option<f32> {
        self.stage?.done().map(|_| self.done)
    }

    /// How long the build has run.
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// About how long is left, once there is enough to tell it by.
    pub fn left(&self) -> Option<Duration> {
        self.done()?;
        let (at, left) = self.left?;
        left.checked_sub(at.elapsed())
            .filter(|left| !left.is_zero())
    }
}

/// About how long is left of work that is `done`, from 0 to 1, after `elapsed`, taking the
/// rest to go as fast. `None` early on, when that would be a guess.
pub fn time_left(elapsed: Duration, done: f32) -> Option<Duration> {
    let enough = elapsed >= Duration::from_secs(3) && (0.1..1.0).contains(&done);
    enough.then(|| elapsed.mul_f32((1.0 - done) / done))
}

/// A build running on a thread of its own.
pub struct Running {
    messages: Receiver<Message>,
    thread: Option<JoinHandle<()>>,
    name: String,
    out: PathBuf,
    track: Track,
    number: Option<u32>,
}

impl Running {
    /// Starts `work`, a build of the game `name` into `out`, on a new thread. It is given
    /// what to say its steps to.
    pub fn start(
        name: String,
        out: PathBuf,
        work: impl FnOnce(&mut dyn FnMut(Said)) -> Result<Report, String> + Send + 'static,
    ) -> Running {
        let (send, messages) = channel();
        let thread = std::thread::Builder::new()
            .name("build".to_owned())
            .spawn(move || {
                let result = work(&mut |said| {
                    let _ = send.send(Message::Said(said));
                });
                let _ = send.send(Message::Done(Box::new(result)));
            })
            .expect("a thread can be started");
        Running {
            messages,
            thread: Some(thread),
            name,
            out,
            track: Track::new(),
            number: None,
        }
    }

    /// Adds the lines said since the last call to `log`, and gives how the build ended if
    /// it is over, its report written.
    pub fn poll(&mut self, log: &mut Vec<String>) -> Option<Ended> {
        let result = loop {
            match self.messages.try_recv() {
                Ok(Message::Said(Said::At(stage, doing))) => self.track.at(stage, doing),
                Ok(Message::Said(Said::Line(line))) => log.push(line),
                Ok(Message::Said(Said::Number(number))) => self.number = Some(number),
                Ok(Message::Done(result)) => break *result,
                Err(TryRecvError::Empty) => return None,
                // The thread ended with no result: it panicked.
                Err(TryRecvError::Disconnected) => {
                    break Err("the build stopped with no result".to_owned())
                }
            }
        };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        Some(Ended {
            file: write_report(&self.name, &self.out, &result, log),
            result,
            took: self.track.elapsed(),
        })
    }

    /// The build number it took instead of the project's, told once.
    pub fn take_number(&mut self) -> Option<u32> {
        self.number.take()
    }

    /// How far the build is.
    pub fn track(&self) -> &Track {
        &self.track
    }
}
