//! Whisper on a graphics card, in the program `cresoedit-whisper` next to this one.
//!
//! It is a program of its own so that it shares the `ggml` libraries of the voice of Live, and so
//! that a crash of a graphics driver does not take the editor down. `scripts/whisper/main.cpp`
//! describes what is said over its input and output. It ends when its input closes, so also with
//! the editor. Only the Linux and Windows packages have it.

#[cfg(all(test, unix))]
mod tests;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf, absolute};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use tracing::info;

use crate::segments::Segment;

/// Names another program to use, for development builds.
const PROGRAM_ENV: &str = "CRESO_WHISPER_PROGRAM";
const PROGRAM_NAME: &str = if cfg!(windows) {
    "cresoedit-whisper.exe"
} else {
    "cresoedit-whisper"
};

/// Longest wait for the model and for a graphics card that is used for the first time.
const START_LIMIT: Duration = Duration::from_secs(60);
/// Longest wait for an answer, on top of half the length of the sound.
const ANSWER_LIMIT: Duration = Duration::from_secs(20);
/// How long the program may take to end by itself.
const STOP_LIMIT: Duration = Duration::from_secs(1);
const STOP_POLL: Duration = Duration::from_millis(10);
/// Longest text of one segment that is believed.
const MOST_TEXT: usize = 1024 * 1024;

/// The program of this installation, if it has one.
pub(crate) fn program() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os(PROGRAM_ENV) {
        return Some(PathBuf::from(named)).filter(|path| path.is_file());
    }
    programs_of(&std::env::current_exe().ok()?).find(|path| path.is_file())
}

/// Where the program of the app at `executable` can be: next to it, and for the console copy
/// `bin\cresoedit.exe` of the Windows package in the folder above.
fn programs_of(executable: &Path) -> impl Iterator<Item = PathBuf> {
    let in_bin = executable
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name.eq_ignore_ascii_case("bin"));
    executable
        .ancestors()
        .skip(1)
        .take(if cfg!(windows) && in_bin { 2 } else { 1 })
        .map(|folder| folder.join(PROGRAM_NAME))
}

/// What the program says when it starts.
#[derive(Debug, PartialEq, Eq)]
enum Greeting {
    /// The model is loaded on this device.
    Ready(String),
    NoGraphicsCard,
}

/// A detected language.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Detected {
    pub(crate) code: String,
    pub(crate) probability: f32,
    /// Probability of the language the caller named.
    pub(crate) named: f32,
}

#[derive(Debug, PartialEq)]
enum Answer {
    Language(Detected),
    Segments(Vec<Segment>),
}

/// The running program with a loaded model. Dropping it frees the graphics card.
#[derive(Debug)]
pub(crate) struct GpuWhisper {
    child: Child,
    /// Whole requests. `None` once the program should end.
    requests: Option<Sender<Vec<u8>>>,
    answers: Receiver<io::Result<Answer>>,
}

impl GpuWhisper {
    /// Loads `model`. Returns `None` when there is no graphics card. Blocks until it is ready.
    pub(crate) fn start(program: &Path, model: &Path) -> io::Result<Option<Self>> {
        let program = absolute(program)?;
        let folder = program.parent().ok_or(io::ErrorKind::NotFound)?;
        let mut command = Command::new(&program);
        command
            .arg(absolute(model)?)
            // It also looks for its libraries in the current folder, which can be a project
            // somebody else wrote.
            .current_dir(folder)
            .env_remove("GGML_BACKEND_PATH");
        creso_core::child_env::hide_console(&mut command);
        Self::run(command, START_LIMIT)
    }

    fn run(mut command: Command, limit: Duration) -> io::Result<Option<Self>> {
        let started = Instant::now();
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn()?;
        let pipes = child.stdin.take().zip(child.stdout.take());
        let (requests, asked) = channel();
        let (answer, answers) = channel();
        let (greet, greeting) = channel();
        // Ends the program on every way out from here.
        let running = Self {
            child,
            requests: Some(requests),
            answers,
        };
        let (input, output) = pipes.ok_or(io::ErrorKind::BrokenPipe)?;
        // A driver that hangs must not hold up the caller, so a thread waits for the answers.
        thread::Builder::new()
            .name(String::from("creso-whisper-gpu"))
            .spawn(move || {
                let mut output = BufReader::new(output);
                let greeting = read_greeting(&mut output);
                if greet.send(greeting).is_ok() {
                    converse(input, output, &asked, &answer);
                }
            })?;
        match greeting
            .recv_timeout(limit)
            .map_err(|_| io::ErrorKind::TimedOut)??
        {
            Greeting::NoGraphicsCard => Ok(None),
            Greeting::Ready(device) => {
                info!(%device, took = ?started.elapsed(), "Loaded Whisper on the graphics card");
                Ok(Some(running))
            }
        }
    }

    /// Finds out the language of `samples` and how likely `named` is.
    pub(crate) fn detect(&self, samples: &[i16], named: Option<&str>) -> io::Result<Detected> {
        let named = named.unwrap_or("-");
        let request = format!("detect {named} {}\n", samples.len());
        match self.ask(request.into_bytes(), samples)? {
            Answer::Language(detected) => Ok(detected),
            Answer::Segments(_) => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    /// Writes down `samples`, spoken in `language`.
    pub(crate) fn write_down(
        &self,
        samples: &[i16],
        language: &str,
        prompt: &str,
    ) -> io::Result<Vec<Segment>> {
        let request = format!(
            "write {language} {} {}\n{prompt}",
            prompt.len(),
            samples.len()
        );
        match self.ask(request.into_bytes(), samples)? {
            Answer::Segments(segments) => Ok(segments),
            Answer::Language(_) => Err(io::ErrorKind::InvalidData.into()),
        }
    }

    /// After an error the answers no longer fit the requests: drop it then.
    fn ask(&self, mut request: Vec<u8>, samples: &[i16]) -> io::Result<Answer> {
        request.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        let sent = self.requests.as_ref().map(|to| to.send(request));
        if !matches!(sent, Some(Ok(()))) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        let millis = u64::try_from(samples.len() / 16 / 2).unwrap_or(u64::MAX);
        self.answers
            .recv_timeout(ANSWER_LIMIT.saturating_add(Duration::from_millis(millis)))
            .map_err(|_| io::ErrorKind::TimedOut)?
    }
}

impl Drop for GpuWhisper {
    fn drop(&mut self) {
        // Closes the input of the program.
        self.requests = None;
        let started = Instant::now();
        while started.elapsed() < STOP_LIMIT {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(STOP_POLL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn converse(
    mut input: ChildStdin,
    mut output: BufReader<ChildStdout>,
    asked: &Receiver<Vec<u8>>,
    answers: &Sender<io::Result<Answer>>,
) {
    for request in asked {
        let answer = input
            .write_all(&request)
            .and_then(|()| input.flush())
            .and_then(|()| read_answer(&mut output));
        let failed = answer.is_err();
        if answers.send(answer).is_err() || failed {
            return;
        }
    }
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn read_line(output: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    if output.take(1024).read_line(&mut line)? == 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    line.truncate(line.trim_end().len());
    Ok(line)
}

fn read_greeting(output: &mut impl BufRead) -> io::Result<Greeting> {
    let line = read_line(output)?;
    match line.split_once(' ') {
        Some(("ready", device)) => Ok(Greeting::Ready(device.to_owned())),
        None if line == "none" => Ok(Greeting::NoGraphicsCard),
        _ => Err(invalid()),
    }
}

fn read_answer(output: &mut impl BufRead) -> io::Result<Answer> {
    let line = read_line(output)?;
    let fields: Vec<&str> = line.split(' ').collect();
    match fields.as_slice() {
        ["language", code, probability, named] => Ok(Answer::Language(Detected {
            code: (*code).to_owned(),
            probability: probability.parse().map_err(|_| invalid())?,
            named: named.parse().map_err(|_| invalid())?,
        })),
        ["segments", count] => {
            let count: usize = count.parse().map_err(|_| invalid())?;
            (0..count)
                .map(|_| read_segment(output))
                .collect::<io::Result<_>>()
                .map(Answer::Segments)
        }
        ["error"] => Err(io::Error::other("Whisper failed on the graphics card")),
        _ => Err(invalid()),
    }
}

fn read_segment(output: &mut impl BufRead) -> io::Result<Segment> {
    let line = read_line(output)?;
    let (probability, bytes) = line.split_once(' ').ok_or_else(invalid)?;
    let bytes: usize = bytes.parse().map_err(|_| invalid())?;
    if bytes > MOST_TEXT {
        return Err(invalid());
    }
    let mut text = vec![0; bytes];
    output.read_exact(&mut text)?;
    Ok(Segment {
        // Whisper can cut a letter in half at the end of a segment.
        text: String::from_utf8_lossy(&text).into_owned(),
        no_speech_prob: probability.parse().map_err(|_| invalid())?,
    })
}
