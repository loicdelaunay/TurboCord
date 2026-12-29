//! A process that decodes, seen from the application.

use super::{
    FLAG, Which,
    guard::Guard,
    rights,
    wire::{Answer, Question},
};
use crate::Error;
use parking_lot::Mutex;
use std::{
    ffi::OsString,
    io,
    path::Path,
    process::{Child, Command, Stdio},
    sync::Arc,
    time::Duration,
};

/// To start: a large program, a codec and sometimes a graphics card, on a machine that may be busy.
const START: Duration = Duration::from_secs(20);
/// For one picture, a few milliseconds usually.
const PICTURE: Duration = Duration::from_secs(5);

pub struct Process {
    pipes: rights::Pipes,
    guard: Arc<Guard>,
    ended: Arc<dyn Fn() + Send + Sync>,
    /// See [`super::codec::name`].
    pub codec: u32,
    #[cfg_attr(not(feature = "testing"), expect(dead_code, reason = "only a test asks"))]
    pub way: rights::Way,
}

impl Process {
    /// Only returns once it is ready to read what strangers send.
    pub fn start(program: &Path, which: &Which) -> Result<Self, Error> {
        let mut last = Error::Unsupported;
        for way in rights::WAYS {
            match Self::start_in(program, which, *way) {
                Ok(process) => return Ok(process),
                Err(e) => {
                    tracing::debug!(?way, "a video decoder did not start: {e}");
                    last = e;
                }
            }
        }
        Err(last)
    }

    fn start_in(program: &Path, which: &Which, way: rights::Way) -> Result<Self, Error> {
        let mut args: Vec<OsString> = vec![FLAG.into(), env!("CARGO_PKG_VERSION").into(), way.name().into()];
        args.extend(which.to_args());
        let (pipes, ended) = rights::spawn(program, &args, which, way).map_err(|e| Error::Other(e.to_string()))?;
        let kill = ended.clone();
        let mut process = Self { pipes, guard: Guard::new(move || kill()), ended, codec: 0, way };
        process.guard.arm(START);
        let ready = Answer::read(&mut process.pipes.output, None, &mut Vec::new());
        process.guard.rest();
        match ready {
            Ok(Answer::Ready(codec)) => process.codec = codec,
            // Without its rights given up, it did not even begin.
            Ok(_) | Err(_) => return Err(Error::Unsupported),
        }
        Ok(process)
    }

    pub fn ask(&mut self, question: Question, data: &[u8], planar: &mut Vec<u8>) -> io::Result<Answer> {
        self.guard.arm(PICTURE);
        let answer = question
            .write(&mut self.pipes.input, data)
            .and_then(|()| Answer::read(&mut self.pipes.output, question.show, planar));
        self.guard.rest();
        answer
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        (self.ended)();
    }
}

/// With the pipes of the standard library, and none of our environment: it may hold secrets.
pub fn spawn(
    program: &Path,
    args: &[OsString],
    kept: &[&str],
) -> io::Result<(rights::Pipes, Arc<dyn Fn() + Send + Sync>)> {
    let mut command = Command::new(program);
    command.args(args).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    command.envs(kept.iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn()?;
    let pipes = child.stdin.take().zip(child.stdout.take());
    let end = |child: &mut Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    let Some((input, output)) = pipes else {
        end(&mut child);
        return Err(io::ErrorKind::BrokenPipe.into());
    };
    let child = Mutex::new(child);
    Ok((rights::Pipes { input: file(input), output: file(output) }, Arc::new(move || end(&mut child.lock()))))
}

#[cfg(unix)]
fn file(pipe: impl Into<std::os::fd::OwnedFd>) -> std::fs::File {
    std::fs::File::from(pipe.into())
}

#[cfg(windows)]
fn file(pipe: impl Into<std::os::windows::io::OwnedHandle>) -> std::fs::File {
    std::fs::File::from(pipe.into())
}
