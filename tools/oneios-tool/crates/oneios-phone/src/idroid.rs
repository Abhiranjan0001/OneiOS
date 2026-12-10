//! Launch the separately installed iDroid Android app. No OneiOS staging or guest control.

use crate::adb::{last_lines, Adb, Ran};
use anyhow::{bail, Result};

const LAUNCH: &str =
    "am start -W --user current -a android.intent.action.MAIN -c android.intent.category.LAUNCHER -p dev.idroid.panel";

pub(super) fn launch(adb: &Adb) -> Result<()> {
    check_launch(&adb.shell(LAUNCH)?)?;
    println!("Android opened iDroid; finish any setup in the app. This is not a OneiOS session.");
    Ok(())
}

fn check_launch(response: &Ran) -> Result<()> {
    let output = format!("{}\n{}", response.out, response.err);
    // Some Android versions print launch failures but still return a shell exit code of zero.
    let error = output.lines().map(str::trim).any(|line| line.starts_with("Error:") || line.starts_with("Error type"));
    let confirmed = response.out.lines().any(|line| line.trim() == "Status: ok");
    if response.ok() && confirmed && !error {
        return Ok(());
    }
    bail!(
        "Android could not open iDroid (status {}): {}. Check that Android is running and iDroid is installed and enabled for the current user.",
        response.status,
        last_lines(&output, 4)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(status: i32, out: &str, err: &str) -> Ran {
        Ran { status, out: out.into(), err: err.into() }
    }

    #[test]
    fn launch_accepts_android_confirmation_and_already_running() {
        assert!(check_launch(&response(0, "Starting: Intent {}\nStatus: ok\nComplete\n", "")).is_ok());
        assert!(check_launch(&response(
            0,
            "Status: ok",
            "Warning: Activity not started, its current task has been brought to the front"
        ))
        .is_ok());
    }

    #[test]
    fn launch_rejects_unresolved_activities_transport_errors_and_missing_confirmation() {
        for r in [
            response(0, "Starting: Intent {}\nError: Activity not started, unable to resolve Intent", ""),
            response(0, "Status: ok", "Error type 3"),
            response(255, "", "adb: device offline"),
            response(0, "Starting: Intent {}", ""),
            response(0, "Status: timeout", ""),
        ] {
            assert!(check_launch(&r).is_err());
        }
    }
}
