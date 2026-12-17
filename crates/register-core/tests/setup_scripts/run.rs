//! Runs the shell scripts under test with a time limit, so one that never ends fails its test
//! instead of holding up the whole job.

use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(60);

pub fn start(command: &mut Command) -> Child {
    #[cfg(unix)]
    command.process_group(0);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// Types `typed`, closes the input and waits for the script to end.
pub fn finish(mut child: Child, typed: &str) -> Output {
    child
        .stdin
        .take()
        .unwrap()
        .write_all(typed.as_bytes())
        .unwrap();
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let status = wait(&mut child);
    Output {
        status,
        stdout: stdout.join().unwrap(),
        stderr: stderr.join().unwrap(),
    }
}

pub fn wait(child: &mut Child) -> ExitStatus {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if started.elapsed() > LIMIT {
            stop(child);
            panic!("the script was still running after {LIMIT:?} and was stopped");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Ends the script and everything it started.
pub fn stop(child: &mut Child) {
    #[cfg(unix)]
    let result = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .output();
    #[cfg(windows)]
    let result = Command::new("taskkill.exe")
        .args(["/F", "/T", "/PID", &child.id().to_string()])
        .output();
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        result.unwrap().status.success(),
        "could not stop the script's process tree"
    );
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            pipe.read_to_end(&mut bytes).unwrap();
        }
        bytes
    })
}

#[test]
fn stopping_a_script_also_stops_the_child_holding_its_output_open() {
    let state = crate::stand_in::folder(&[]);
    let state = state.path();
    let script = state.join("hang.sh");
    std::fs::write(&script, "bash -c 'touch ready; sleep 30' & wait\n").unwrap();
    let mut child = crate::stand_in::start(state, &script, &[]);
    let output = read_all(child.stdout.take());
    let started = Instant::now();
    while !state.join("ready").exists() && started.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(20));
    }

    stop(&mut child);

    assert!(state.join("ready").exists());
    assert!(output.join().unwrap().is_empty());
    assert!(started.elapsed() < Duration::from_secs(20));
}
