pub mod watch;

use std::process::Child;
use std::thread;
use std::time::Duration;
use watch::Watcher;

pub const POLL: Duration = Duration::from_millis(50);

pub fn stop(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

pub fn wait_for_change(watcher: &mut Watcher) -> Result<(), String> {
    while !watcher.changed()? {
        thread::sleep(POLL);
    }
    Ok(())
}
