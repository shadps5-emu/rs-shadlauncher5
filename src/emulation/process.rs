use crate::library::title::Title;
use crate::versions::InstalledVersion;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum LaunchConfig {
    PerGame,
    Global,
    Clean,
}

#[derive(Clone, Copy)]
pub enum Control {
    Pause,
    Resume,
    Stop,
}

pub enum Event {
    Output { text: String, stderr: bool },
    ControlsReady(bool),
    ControlFailed { control: Control, error: String },
    Finished(Result<ExitStatus, String>),
}

enum Request {
    Start { controls: bool },
    Control(Control),
    Relaunch(Vec<String>),
}

pub struct Session {
    pub events: Receiver<Event>,
    requests: Sender<Request>,
}

impl Session {
    pub fn control(&self, control: Control) -> bool {
        self.requests.send(Request::Control(control)).is_ok()
    }
}

pub fn launch(version: InstalledVersion, title: Title, config: LaunchConfig) -> std::io::Result<Session> {
    let (sender, receiver) = mpsc::sync_channel(1024);
    let (requests, incoming) = mpsc::channel();
    let protocol = requests.clone();
    thread::Builder::new()
        .name("shadps4-session".into())
        .spawn(move || {
            let result = crate::config::storage::user_directory()
                .map_err(|error| error.to_string())
                .and_then(|user_dir| run(&version, &title, config, &user_dir, &sender, protocol, incoming));
            let _ = sender.send(Event::Finished(result));
        })?;
    Ok(Session {
        events: receiver,
        requests,
    })
}

fn run(
    version: &InstalledVersion,
    title: &Title,
    config: LaunchConfig,
    user_dir: &Path,
    sender: &SyncSender<Event>,
    protocol: Sender<Request>,
    requests: Receiver<Request>,
) -> Result<ExitStatus, String> {
    let executable = version.executable().map_err(|error| {
        format!("Could not find the executable for {} at {}: {error}", version.name, version.path.display())
    })?;
    let game_dir = title.app_path.as_ref().ok_or("The base game is missing.")?;
    let eboot = std::path::absolute(game_dir.join("eboot.bin")).map_err(|error| error.to_string())?;
    if !eboot.is_file() {
        return Err(format!("Game executable is missing: {}", eboot.display()));
    }

    // shadPS4 resolves both config.json and custom_configs from the portable user directory.
    let work_dir = user_dir.parent().ok_or("The user directory has no parent.")?;
    let config_flag = match config {
        LaunchConfig::PerGame => None,
        LaunchConfig::Global => Some("--config-global"),
        LaunchConfig::Clean => Some("--config-clean"),
    };
    let mut args = vec!["--game".into(), eboot.into_os_string()];
    loop {
        let mut command = Command::new(&executable);
        command
            .current_dir(work_dir)
            .env("SHADPS4_ENABLE_IPC", "true")
            .args(config_flag)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = command
            .spawn()
            .map_err(|error| format!("Could not start {}: {error}", executable.display()))?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let (status, relaunch) = thread::scope(|scope| {
            scope.spawn(|| read_output(stdout, None, sender));
            scope.spawn(|| read_output(stderr, Some(&protocol), sender));
            supervise(&mut child, stdin, &requests, sender)
        })?;
        let Some(next_args) = relaunch else {
            return Ok(status);
        };
        args = next_args.into_iter().map(Into::into).collect();
    }
}

fn supervise(
    child: &mut Child,
    mut stdin: ChildStdin,
    requests: &Receiver<Request>,
    sender: &SyncSender<Event>,
) -> Result<(ExitStatus, Option<Vec<String>>), String> {
    let mut controls = false;
    let mut stop_deadline = None;
    let mut relaunch = None;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| format!("Could not wait for shadPS4: {error}"))?
        {
            return Ok((status, relaunch));
        }
        if stop_deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            stop_deadline = None;
            match child.kill() {
                Ok(()) => {
                    return child
                        .wait()
                        .map(|status| (status, relaunch))
                        .map_err(|error| format!("Could not wait for shadPS4: {error}"));
                }
                Err(error) => {
                    let _ = sender.send(Event::ControlFailed {
                        control: Control::Stop,
                        error: format!("Could not stop shadPS4: {error}"),
                    });
                }
            }
        }
        match requests.recv_timeout(Duration::from_millis(32)) {
            Ok(Request::Start { controls: supported }) => match stdin.write_all(b"RUN\nSTART\n") {
                Ok(()) => {
                    controls = supported;
                    let _ = sender.send(Event::ControlsReady(supported));
                }
                Err(error) => {
                    let _ = sender.send(Event::Output {
                        text: format!("Could not start the shadPS4 session: {error}"),
                        stderr: true,
                    });
                    stop_deadline = Some(Instant::now());
                }
            },
            Ok(Request::Control(Control::Stop)) => {
                relaunch = None;
                let grace = if controls && stdin.write_all(b"STOP\n").is_ok() {
                    Duration::from_secs(5)
                } else {
                    Duration::ZERO
                };
                stop_deadline = Some(Instant::now() + grace);
            }
            Ok(Request::Relaunch(args)) if stop_deadline.is_none() => {
                // A game can ask shadPS4 to relaunch with a different guest executable.
                let _ = sender.send(Event::ControlsReady(false));
                relaunch = Some(args);
                let _ = stdin.write_all(b"STOP\n");
                stop_deadline = Some(Instant::now() + Duration::from_secs(5));
            }
            Ok(Request::Relaunch(_)) => {}
            Ok(Request::Control(control)) => {
                let command = match control {
                    Control::Pause => b"PAUSE\n".as_slice(),
                    Control::Resume => b"RESUME\n".as_slice(),
                    Control::Stop => unreachable!(),
                };
                if let Err(error) = stdin.write_all(command) {
                    let _ = sender.send(Event::ControlFailed {
                        control,
                        error: format!("Could not control shadPS4: {error}"),
                    });
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => unreachable!("protocol sender is alive"),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn read_output(stream: impl Read, protocol: Option<&Sender<Request>>, sender: &SyncSender<Event>) {
    let mut stream = BufReader::new(stream);
    let mut bytes = Vec::new();
    let stderr = protocol.is_some();
    let mut handshake = None;
    let mut connected = false;
    let mut restart = None::<(usize, Vec<String>)>;
    loop {
        bytes.clear();
        let text = match stream.read_until(b'\n', &mut bytes) {
            Ok(0) => break,
            Ok(_) => String::from_utf8_lossy(&bytes)
                .trim_end_matches(['\r', '\n'])
                .to_owned(),
            Err(error) => {
                let _ = sender.send(Event::Output {
                    text: format!("Could not read shadPS4 output: {error}"),
                    stderr: true,
                });
                break;
            }
        };
        if let Some(protocol) = protocol
            && let Some(message) = text.strip_prefix(';')
        {
            match message {
                "#IPC_ENABLED" if !connected => {
                    handshake = Some(false);
                    continue;
                }
                "ENABLE_EMU_CONTROL" if handshake.is_some() => {
                    handshake = Some(true);
                    continue;
                }
                "#IPC_END" if handshake.is_some() => {
                    let controls = handshake.take().unwrap_or_default();
                    connected = true;
                    let _ = protocol.send(Request::Start { controls });
                    continue;
                }
                "RESTART" if connected && restart.is_none() => {
                    restart = Some((0, Vec::new()));
                    continue;
                }
                count if matches!(restart, Some((0, _))) => {
                    restart = count
                        .parse::<u16>()
                        .ok()
                        .filter(|&count| count > 0)
                        .map(|count| (usize::from(count), Vec::new()));
                    continue;
                }
                arg if restart.is_some() => {
                    let (count, args) = restart.as_mut().expect("collecting relaunch arguments");
                    args.push(arg.to_owned());
                    if args.len() == *count
                        && let Some((_, args)) = restart.take()
                    {
                        let _ = protocol.send(Request::Relaunch(args));
                    }
                    continue;
                }
                _ if handshake.is_some() => continue,
                _ => {}
            }
        }
        if sender.send(Event::Output { text, stderr }).is_err() {
            break;
        }
    }
}
