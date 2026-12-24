// Command-line parsing. Kept dependency-free: the surface is small and a
// hand-written parser keeps exit codes and usage errors predictable.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::AppError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TransportKind {
    Usb,
    Wifi,
}

impl TransportKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Usb => "usb",
            Self::Wifi => "wifi",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Usb => 7100,
            Self::Wifi => 7200,
        }
    }

    fn parse(value: &str) -> Result<Self, AppError> {
        match value {
            "usb" => Ok(Self::Usb),
            "wifi" | "lan" => Ok(Self::Wifi),
            other => Err(AppError::usage(format!(
                "invalid transport '{other}' (expected usb or wifi)"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceControlAction {
    ScreenOff,
    StayAwakeOn,
    StayAwakeOff,
    Power,
    VolumeUp,
    VolumeDown,
}

impl DeviceControlAction {
    pub fn parse_cli(raw: &str) -> Option<Self> {
        match raw {
            "screen-off" | "screen_off" => Some(Self::ScreenOff),
            "stay-awake-on" | "stay_awake_on" => Some(Self::StayAwakeOn),
            "stay-awake-off" | "stay_awake_off" => Some(Self::StayAwakeOff),
            "power" => Some(Self::Power),
            "volume-up" | "volume_up" => Some(Self::VolumeUp),
            "volume-down" | "volume_down" => Some(Self::VolumeDown),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ScreenOff => "screen_off",
            Self::StayAwakeOn => "stay_awake_on",
            Self::StayAwakeOff => "stay_awake_off",
            Self::Power => "power",
            Self::VolumeUp => "volume_up",
            Self::VolumeDown => "volume_down",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum InputCommand {
    Tap { x: f32, y: f32 },
    Key { keycode: u32 },
    Scroll { hscroll: f32, vscroll: f32 },
    DeviceControl { control: DeviceControlAction },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Connect {
        target: String,
        transport: TransportKind,
        port: u16,
    },
    Disconnect,
    Status,
    Diagnose,
    Trust {
        sas: Option<String>,
    },
    Input(InputCommand),
    Screenshot {
        output: PathBuf,
    },
    Completions {
        shell: Shell,
    },
    Help,
    Version,
    /// Internal detached session process spawned by `connect`.
    SessionDaemon {
        target: String,
        transport: TransportKind,
        port: u16,
        result_file: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cli {
    pub json: bool,
    pub command: Command,
}

pub const HELP: &str = "\
openmirror — headless OpenMirror CLI

USAGE:
    openmirror [--json] <COMMAND>

COMMANDS:
    connect <device> [--transport usb|wifi] [--port <port>]  Start an encrypted session
    disconnect                                               End the active session
    status                                                   Show session status (always exits 0)
    diagnose                                                 Run redacted connectivity diagnostics
    trust --sas \"<six words>\"                              Confirm the session SAS
    input tap <x> <y>                                        Send a tap at device pixels
    input key <keycode>                                      Send an Android keycode (down+up)
    input scroll <hscroll> <vscroll>                         Send a scroll event
    input device <screen-off|stay-awake-on|stay-awake-off|power|volume-up|volume-down>
                                                             Send a trusted device control
    screenshot [--output <path>]                             Save a PNG screenshot
    completions <bash|zsh|fish>                              Print shell completions
    help                                                     Show this help
    version                                                  Show the version

GLOBAL:
    --json    Machine-readable output (stable shape; errors use the same stream)

EXIT CODES:
    0  success
    1  runtime or session error
    2  usage error
";

pub fn parse(args: Vec<String>) -> Result<Cli, AppError> {
    let mut json = false;
    let mut rest = Vec::with_capacity(args.len());
    for arg in args {
        if arg == "--json" {
            json = true;
        } else {
            rest.push(arg);
        }
    }

    if rest.is_empty() {
        return Err(AppError::usage("missing command (try 'openmirror help')"));
    }
    if matches!(rest[0].as_str(), "help" | "--help" | "-h")
        || rest.iter().any(|a| a == "--help" || a == "-h")
    {
        return Ok(Cli {
            json,
            command: Command::Help,
        });
    }
    if matches!(rest[0].as_str(), "version" | "--version" | "-V") {
        return Ok(Cli {
            json,
            command: Command::Version,
        });
    }

    let command_name = rest.remove(0);
    let command = match command_name.as_str() {
        "connect" => {
            let mut target = None;
            let mut transport = TransportKind::Usb;
            let mut port = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--transport" | "-t" => {
                        transport =
                            TransportKind::parse(next_value(&rest, &mut i, "--transport")?)?;
                    }
                    "--port" | "-p" => {
                        let raw = next_value(&rest, &mut i, "--port")?;
                        port = Some(parse_port(raw)?);
                    }
                    flag if flag.starts_with('-') => {
                        return Err(AppError::usage(format!("unknown option: {flag}")));
                    }
                    value => {
                        if target.is_some() {
                            return Err(AppError::usage("connect takes a single device target"));
                        }
                        target = Some(value.to_string());
                    }
                }
                i += 1;
            }
            let target =
                target.ok_or_else(|| AppError::usage("connect requires a device target"))?;
            validate_target(&target)?;
            // `host:port` is a LAN convenience only; USB serials may contain
            // ':' (adb-over-TCP) and must stay verbatim.
            let (target, target_port) = if transport == TransportKind::Wifi {
                split_target_port(&target)
            } else {
                (target, None)
            };
            let port = port
                .or(target_port)
                .unwrap_or_else(|| transport.default_port());
            Command::Connect {
                target,
                transport,
                port,
            }
        }
        "disconnect" => {
            require_no_args(&rest, "disconnect")?;
            Command::Disconnect
        }
        "status" => {
            require_no_args(&rest, "status")?;
            Command::Status
        }
        "diagnose" => {
            require_no_args(&rest, "diagnose")?;
            Command::Diagnose
        }
        "trust" => {
            let mut sas = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--sas" => {
                        sas = Some(next_value(&rest, &mut i, "--sas")?.to_string());
                    }
                    flag => return Err(AppError::usage(format!("unknown option: {flag}"))),
                }
                i += 1;
            }
            let sas = sas.ok_or_else(|| {
                AppError::usage(
                    "trust requires --sas \"<six words>\" (compare with 'openmirror status')",
                )
            })?;
            if sas.trim().is_empty() {
                return Err(AppError::usage("--sas must not be empty"));
            }
            Command::Trust { sas: Some(sas) }
        }
        "input" => parse_input(rest)?,
        "screenshot" => {
            let mut output = PathBuf::from("screenshot.png");
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--output" | "-o" => {
                        let raw = next_value(&rest, &mut i, "--output")?;
                        if raw.is_empty() {
                            return Err(AppError::usage("--output must not be empty"));
                        }
                        output = PathBuf::from(raw);
                    }
                    flag => return Err(AppError::usage(format!("unknown option: {flag}"))),
                }
                i += 1;
            }
            Command::Screenshot { output }
        }
        "completions" => {
            if rest.len() != 1 {
                return Err(AppError::usage(
                    "completions requires a shell: bash, zsh, or fish",
                ));
            }
            let shell = match rest[0].as_str() {
                "bash" => Shell::Bash,
                "zsh" => Shell::Zsh,
                "fish" => Shell::Fish,
                other => {
                    return Err(AppError::usage(format!(
                        "unsupported shell '{other}' (expected bash, zsh, or fish)"
                    )))
                }
            };
            Command::Completions { shell }
        }
        "__session-daemon" => {
            let mut target = None;
            let mut transport = TransportKind::Usb;
            let mut port = None;
            let mut result_file = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--transport" | "-t" => {
                        transport =
                            TransportKind::parse(next_value(&rest, &mut i, "--transport")?)?;
                    }
                    "--port" | "-p" => {
                        let raw = next_value(&rest, &mut i, "--port")?;
                        port = Some(parse_port(raw)?);
                    }
                    "--result-file" => {
                        result_file =
                            Some(PathBuf::from(next_value(&rest, &mut i, "--result-file")?));
                    }
                    flag if flag.starts_with('-') => {
                        return Err(AppError::usage(format!("unknown option: {flag}")));
                    }
                    value => {
                        if target.is_some() {
                            return Err(AppError::usage(
                                "session daemon takes a single device target",
                            ));
                        }
                        target = Some(value.to_string());
                    }
                }
                i += 1;
            }
            let target =
                target.ok_or_else(|| AppError::usage("session daemon requires a target"))?;
            let port = port.unwrap_or_else(|| transport.default_port());
            let result_file = result_file
                .ok_or_else(|| AppError::usage("session daemon requires --result-file"))?;
            Command::SessionDaemon {
                target,
                transport,
                port,
                result_file,
            }
        }
        other => {
            return Err(AppError::usage(format!(
                "unknown command '{other}' (try 'openmirror help')"
            )))
        }
    };

    Ok(Cli { json, command })
}

fn parse_input(rest: Vec<String>) -> Result<Command, AppError> {
    let Some(action) = rest.first() else {
        return Err(AppError::usage(
            "input requires a subcommand: tap, key, scroll, or device",
        ));
    };
    let args = &rest[1..];
    let command = match action.as_str() {
        "tap" => {
            if args.len() != 2 {
                return Err(AppError::usage("input tap requires <x> <y>"));
            }
            InputCommand::Tap {
                x: parse_coordinate(&args[0], "x")?,
                y: parse_coordinate(&args[1], "y")?,
            }
        }
        "key" => {
            if args.len() != 1 {
                return Err(AppError::usage("input key requires <keycode>"));
            }
            let keycode = args[0]
                .parse::<u32>()
                .map_err(|_| AppError::usage(format!("invalid keycode: {}", args[0])))?;
            InputCommand::Key { keycode }
        }
        "scroll" => {
            if args.len() != 2 {
                return Err(AppError::usage("input scroll requires <hscroll> <vscroll>"));
            }
            InputCommand::Scroll {
                hscroll: parse_finite(&args[0], "hscroll")?,
                vscroll: parse_finite(&args[1], "vscroll")?,
            }
        }
        "device" => {
            if args.len() != 1 {
                return Err(AppError::usage(
                    "input device requires <screen-off|stay-awake-on|stay-awake-off|power|volume-up|volume-down>",
                ));
            }
            let control = DeviceControlAction::parse_cli(&args[0]).ok_or_else(|| {
                AppError::usage(format!(
                    "invalid device control '{}' (expected screen-off, stay-awake-on, stay-awake-off, power, volume-up, or volume-down)",
                    args[0]
                ))
            })?;
            InputCommand::DeviceControl { control }
        }
        other => {
            return Err(AppError::usage(format!(
                "unknown input subcommand '{other}' (expected tap, key, scroll, or device)"
            )))
        }
    };
    Ok(Command::Input(command))
}

fn next_value<'a>(args: &'a [String], index: &mut usize, flag: &str) -> Result<&'a str, AppError> {
    *index += 1;
    args.get(*index)
        .map(String::as_str)
        .ok_or_else(|| AppError::usage(format!("{flag} requires a value")))
}

fn parse_port(raw: &str) -> Result<u16, AppError> {
    let port = raw
        .parse::<u16>()
        .map_err(|_| AppError::usage(format!("invalid port: {raw}")))?;
    if port == 0 {
        return Err(AppError::usage("port must be between 1 and 65535"));
    }
    Ok(port)
}

fn parse_finite(raw: &str, name: &str) -> Result<f32, AppError> {
    let value = raw
        .parse::<f32>()
        .map_err(|_| AppError::usage(format!("invalid {name}: {raw}")))?;
    if !value.is_finite() {
        return Err(AppError::usage(format!("{name} must be finite")));
    }
    Ok(value)
}

fn parse_coordinate(raw: &str, name: &str) -> Result<f32, AppError> {
    let value = parse_finite(raw, name)?;
    if value < 0.0 {
        return Err(AppError::usage(format!("{name} must not be negative")));
    }
    Ok(value)
}

fn validate_target(target: &str) -> Result<(), AppError> {
    if target.trim().is_empty() {
        return Err(AppError::usage("device target must not be empty"));
    }
    Ok(())
}

/// Wi-Fi targets may be written `host:port`; `--port` always wins.
fn split_target_port(target: &str) -> (String, Option<u16>) {
    if target.matches(':').count() == 1 {
        if let Some((host, raw_port)) = target.rsplit_once(':') {
            if !host.is_empty() && !host.contains('[') {
                if let Ok(port) = raw_port.parse::<u16>() {
                    if port != 0 {
                        return (host.to_string(), Some(port));
                    }
                }
            }
        }
    }
    (target.to_string(), None)
}

fn require_no_args(args: &[String], name: &str) -> Result<(), AppError> {
    if !args.is_empty() {
        return Err(AppError::usage(format!(
            "{name} does not accept arguments: {}",
            args.join(" ")
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(args: &[&str]) -> Cli {
        parse(args.iter().map(|s| s.to_string()).collect()).expect("expected valid CLI")
    }

    fn parse_err(args: &[&str]) -> AppError {
        parse(args.iter().map(|s| s.to_string()).collect()).expect_err("expected usage error")
    }

    #[test]
    fn connect_defaults_to_usb_and_port_7100() {
        let cli = parse_ok(&["connect", "SER123"]);
        assert_eq!(
            cli.command,
            Command::Connect {
                target: "SER123".into(),
                transport: TransportKind::Usb,
                port: 7100,
            }
        );

        // USB serials may themselves be host:port (adb over TCP).
        assert_eq!(
            parse_ok(&["connect", "192.0.2.10:5555"]).command,
            Command::Connect {
                target: "192.0.2.10:5555".into(),
                transport: TransportKind::Usb,
                port: 7100,
            }
        );
    }

    #[test]
    fn connect_accepts_transport_port_and_json_anywhere() {
        let cli = parse_ok(&["connect", "phone.local:7444", "--json", "-t", "wifi"]);
        assert!(cli.json);
        assert_eq!(
            cli.command,
            Command::Connect {
                target: "phone.local".into(),
                transport: TransportKind::Wifi,
                port: 7444,
            }
        );

        let cli = parse_ok(&[
            "--json",
            "connect",
            "SER",
            "--transport",
            "wifi",
            "--port",
            "9000",
        ]);
        assert_eq!(
            cli.command,
            Command::Connect {
                target: "SER".into(),
                transport: TransportKind::Wifi,
                port: 9000,
            }
        );
    }

    #[test]
    fn connect_rejects_missing_target_and_bad_values() {
        assert!(parse_err(&["connect"]).usage);
        assert!(parse_err(&["connect", "SER", "--transport", "bluetooth"]).usage);
        assert!(parse_err(&["connect", "SER", "--port", "0"]).usage);
        assert!(parse_err(&["connect", "SER", "--port", "abc"]).usage);
        assert!(parse_err(&["connect", "SER", "--bogus"]).usage);
    }

    #[test]
    fn session_commands_parse() {
        assert_eq!(parse_ok(&["disconnect"]).command, Command::Disconnect);
        assert_eq!(parse_ok(&["status"]).command, Command::Status);
        assert_eq!(parse_ok(&["diagnose"]).command, Command::Diagnose);
        assert!(parse_err(&["diagnose", "extra"]).usage);
        assert_eq!(
            parse_ok(&["trust", "--sas", "one two three four five six"]).command,
            Command::Trust {
                sas: Some("one two three four five six".into())
            }
        );
        assert!(parse_err(&["trust"]).usage);
        assert!(parse_err(&["status", "extra"]).usage);
        assert!(parse_err(&["trust", "--sas"]).usage);
    }

    #[test]
    fn input_commands_parse_and_validate() {
        assert_eq!(
            parse_ok(&["input", "tap", "120.5", "240"]).command,
            Command::Input(InputCommand::Tap { x: 120.5, y: 240.0 })
        );
        assert_eq!(
            parse_ok(&["input", "key", "66"]).command,
            Command::Input(InputCommand::Key { keycode: 66 })
        );
        assert_eq!(
            parse_ok(&["input", "scroll", "-10", "25.5"]).command,
            Command::Input(InputCommand::Scroll {
                hscroll: -10.0,
                vscroll: 25.5
            })
        );
        assert_eq!(
            parse_ok(&["input", "device", "screen-off"]).command,
            Command::Input(InputCommand::DeviceControl {
                control: DeviceControlAction::ScreenOff
            })
        );
        assert_eq!(
            parse_ok(&["input", "device", "volume_up"]).command,
            Command::Input(InputCommand::DeviceControl {
                control: DeviceControlAction::VolumeUp
            })
        );

        assert!(parse_err(&["input"]).usage);
        assert!(parse_err(&["input", "tap", "1"]).usage);
        assert!(parse_err(&["input", "tap", "-1", "2"]).usage);
        assert!(parse_err(&["input", "tap", "NaN", "2"]).usage);
        assert!(parse_err(&["input", "key", "home"]).usage);
        assert!(parse_err(&["input", "swipe", "1", "2", "3", "4"]).usage);
        assert!(parse_err(&["input", "scroll", "inf", "0"]).usage);
        assert!(parse_err(&["input", "device"]).usage);
        assert!(parse_err(&["input", "device", "bogus"]).usage);
        assert!(parse_err(&["input", "device", "power", "extra"]).usage);
    }

    #[test]
    fn screenshot_defaults_to_png_and_accepts_output() {
        assert_eq!(
            parse_ok(&["screenshot"]).command,
            Command::Screenshot {
                output: PathBuf::from("screenshot.png")
            }
        );
        assert_eq!(
            parse_ok(&["screenshot", "--output", "/tmp/out.png"]).command,
            Command::Screenshot {
                output: PathBuf::from("/tmp/out.png")
            }
        );
        assert_eq!(
            parse_ok(&["screenshot", "-o", "out.png"]).command,
            Command::Screenshot {
                output: PathBuf::from("out.png")
            }
        );
        assert!(parse_err(&["screenshot", "--output"]).usage);
    }

    #[test]
    fn completions_parse_valid_shells_only() {
        assert_eq!(
            parse_ok(&["completions", "bash"]).command,
            Command::Completions { shell: Shell::Bash }
        );
        assert_eq!(
            parse_ok(&["completions", "zsh"]).command,
            Command::Completions { shell: Shell::Zsh }
        );
        assert_eq!(
            parse_ok(&["completions", "fish"]).command,
            Command::Completions { shell: Shell::Fish }
        );
        assert!(parse_err(&["completions"]).usage);
        assert!(parse_err(&["completions", "powershell"]).usage);
    }

    #[test]
    fn help_version_and_unknown_commands() {
        assert_eq!(parse_ok(&["help"]).command, Command::Help);
        assert_eq!(parse_ok(&["status", "--help"]).command, Command::Help);
        assert_eq!(parse_ok(&["version"]).command, Command::Version);
        let err = parse_err(&["frobnicate"]);
        assert!(err.usage);
        assert_eq!(err.code, "usage");
        assert!(parse_err(&[]).usage);
    }

    #[test]
    fn hidden_daemon_command_parses() {
        let cli = parse_ok(&[
            "__session-daemon",
            "SER",
            "--transport",
            "usb",
            "--port",
            "7100",
            "--result-file",
            "/tmp/ready.json",
        ]);
        assert_eq!(
            cli.command,
            Command::SessionDaemon {
                target: "SER".into(),
                transport: TransportKind::Usb,
                port: 7100,
                result_file: PathBuf::from("/tmp/ready.json"),
            }
        );
    }
}
