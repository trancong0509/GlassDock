use crate::win::apps::RunningWindow;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct CornerService {
    child: Option<Child>,
    last: Vec<u8>,
    retry_after: Option<Instant>,
}

impl CornerService {
    // Runs on the existing poller. Only send handles and process IDs, never titles.
    pub fn sync(&mut self, radius: u32, windows: &[RunningWindow]) {
        if radius == 0 {
            self.stop();
            return;
        }
        if let Some(child) = self.child.as_mut() {
            if matches!(child.try_wait(), Ok(Some(_))) {
                self.child = None;
                self.last.clear();
            }
        }
        if self.child.is_none() {
            if self.retry_after.is_some_and(|limit| Instant::now() < limit) {
                return;
            }
            self.retry_after = Some(Instant::now() + Duration::from_secs(15));
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let Ok(child) = Command::new(exe.with_file_name("GlassDockCorners.exe"))
                .args(["--follow-dock", "--dock-pid", &std::process::id().to_string()])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x08000000) // CREATE_NO_WINDOW
                .spawn()
            else {
                return;
            };
            self.child = Some(child);
        }
        let mut ids: Vec<_> = windows.iter().map(|w| (w.hwnd, w.pid)).collect();
        ids.sort_unstable();
        let Ok(mut line) = serde_json::to_vec(&(radius, ids)) else {
            return;
        };
        line.push(b'\n');
        if line == self.last {
            return;
        }
        if let Some(pipe) = self.child.as_mut().and_then(|c| c.stdin.as_mut()) {
            if pipe.write_all(&line).is_ok() {
                self.last = line;
            } else {
                self.stop();
            }
        }
    }

    fn stop(&mut self) {
        self.retry_after = None;
        self.last.clear();
        if let Some(mut child) = self.child.take() {
            drop(child.stdin.take());
            // Avoid blocking the poller on a slow external application.
            for _ in 0..20 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

impl Drop for CornerService {
    fn drop(&mut self) {
        self.stop();
    }
}
