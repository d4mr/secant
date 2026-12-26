//! An iPhone app in the simulator. The example is a static library, and the
//! `run.sh` beside its package's `Cargo.toml` makes the app of it.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

/// The command that builds the app: `cargo` gets `cargo_flags`.
pub fn build(script: &Path, target: &Path, cargo_flags: &[String], jobs: Option<&str>) -> Command {
    let mut command = Command::new(script);
    command
        .arg("--build-only")
        .env("CARGO_TARGET_DIR", target)
        .env("SECANT_IOS_CARGO_FLAGS", cargo_flags.join(" "))
        // Keep what nothing calls yet, as an edit may call it.
        .env("SECANT_IOS_LINK_FLAGS", "-Xlinker -all_load");
    if let Some(jobs) = jobs {
        command.env("SECANT_JOBS", jobs);
    }
    command
}

/// The app a build made, from what the script printed.
pub fn built(lines: &str) -> Option<PathBuf> {
    lines.lines().rev().find_map(|line| Some(line.strip_prefix("built ")?.into()))
}

/// A simulator to use: `wanted`, or an iPhone, one that runs if there is.
pub fn pick(wanted: Option<&str>) -> Result<String, String> {
    let listed: Value = serde_json::from_str(&simctl(["list", "devices", "available", "--json"])?).map_err(|e| format!("simctl: {e}"))?;
    let devices: Vec<&Value> = listed["devices"].as_object().into_iter().flat_map(|runtimes| runtimes.values()).filter_map(Value::as_array).flatten().collect();
    let udid = |device: &&Value| device["udid"].as_str().map(str::to_string);
    if let Some(wanted) = wanted {
        let found = devices.iter().find(|d| d["udid"] == wanted || d["name"] == wanted);
        return found.and_then(udid).ok_or(format!("no simulator `{wanted}`"));
    }
    let phones: Vec<&&Value> = devices.iter().filter(|d| d["name"].as_str().is_some_and(|name| name.starts_with("iPhone"))).collect();
    let phone = phones.iter().find(|d| d["state"] == "Booted").or(phones.first());
    phone.and_then(|d| udid(d)).ok_or("there is no iPhone simulator; add one in Xcode".into())
}

/// Install `app` on the simulator, started if it is not, and the command
/// that launches it: it prints what the app prints, and ends with it.
pub fn launch(app: &Path, udid: &str) -> Result<Command, String> {
    simctl(["bootstatus", udid, "-b"])?;
    simctl([OsStr::new("install"), udid.as_ref(), app.as_os_str()])?;
    let id = Command::new("plutil").args(["-extract", "CFBundleIdentifier", "raw"]).arg(app.join("Info.plist")).output().map_err(|e| format!("plutil: {e}"))?;
    let mut command = Command::new("xcrun");
    command.args(["simctl", "launch", "--console", "--terminate-running-process", udid]).arg(String::from_utf8_lossy(&id.stdout).trim());
    Ok(command)
}

fn simctl(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Result<String, String> {
    let output = Command::new("xcrun").arg("simctl").args(args).stdin(Stdio::null()).output().map_err(|e| format!("xcrun: {e}"))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        false => Err(format!("simctl: {}", String::from_utf8_lossy(&output.stderr).trim())),
    }
}
