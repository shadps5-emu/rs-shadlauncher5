use crate::library::title::Title;
use crate::versions::InstalledVersion;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;

pub enum Event {
    Output { text: String, stderr: bool },
    Finished(Result<ExitStatus, String>),
}

pub fn launch(version: InstalledVersion, title: Title) -> std::io::Result<Receiver<Event>> {
    let (sender, receiver) = mpsc::sync_channel(1024);
    thread::Builder::new()
        .name("shadps4-session".into())
        .spawn(move || {
            let result = crate::config::storage::user_directory()
                .map_err(|error| error.to_string())
                .and_then(|user_dir| run(&version, &title, &user_dir, &sender));
            let _ = sender.send(Event::Finished(result));
        })?;
    Ok(receiver)
}

fn run(
    version: &InstalledVersion,
    title: &Title,
    user_dir: &Path,
    sender: &SyncSender<Event>,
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
    let mut command = Command::new(&executable);
    command
        .current_dir(work_dir)
        .env_remove("SHADPS4_ENABLE_IPC")
        .arg("--game")
        .arg(eboot)
        .stdin(Stdio::null())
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
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    thread::scope(|scope| {
        scope.spawn(|| read_output(stdout, false, sender));
        scope.spawn(|| read_output(stderr, true, sender));
        child
            .wait()
            .map_err(|error| format!("Could not wait for shadPS4: {error}"))
    })
}

fn read_output(stream: impl Read, stderr: bool, sender: &SyncSender<Event>) {
    let mut stream = BufReader::new(stream);
    let mut bytes = Vec::new();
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
        if sender.send(Event::Output { text, stderr }).is_err() {
            break;
        }
    }
}
