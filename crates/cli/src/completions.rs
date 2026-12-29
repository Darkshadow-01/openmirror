// Basic shell completions (no external generator dependency). Covers the
// top-level commands, input subcommands, transport values, and common flags.

use crate::cli::Shell;

const COMMANDS: &str =
    "connect disconnect status diagnose trust input screenshot completions help version";
const INPUT_ACTIONS: &str = "tap key scroll device";
const TRANSPORTS: &str = "usb wifi";

pub fn script(shell: Shell) -> String {
    match shell {
        Shell::Bash => bash(),
        Shell::Zsh => zsh(),
        Shell::Fish => fish(),
    }
}

fn bash() -> String {
    format!(
        r#"_openmirror() {{
    local cur prev words cword
    _init_completion || return
    case "${{words[1]}}" in
        input)
            if [[ $cword -eq 2 ]]; then
                COMPREPLY=( $(compgen -W "{INPUT_ACTIONS}" -- "$cur") )
            fi
            return 0
            ;;
        completions)
            if [[ $cword -eq 2 ]]; then
                COMPREPLY=( $(compgen -W "bash zsh fish" -- "$cur") )
            fi
            return 0
            ;;
        connect)
            case "$prev" in
                --transport|-t) COMPREPLY=( $(compgen -W "{TRANSPORTS}" -- "$cur") ); return 0 ;;
                --port|-p) return 0 ;;
            esac
            ;;
    esac
    if [[ $cword -eq 1 ]]; then
        COMPREPLY=( $(compgen -W "{COMMANDS}" -- "$cur") )
        return 0
    fi
    COMPREPLY=( $(compgen -W "--json --help --version --transport --port --sas --output" -- "$cur") )
}}
complete -F _openmirror openmirror
"#
    )
}

fn zsh() -> String {
    format!(
        r#"#compdef openmirror
_openmirror() {{
    local -a commands
    commands=(
        'connect:start an encrypted session'
        'disconnect:end the active session'
        'status:show session status'
        'trust:confirm the session SAS'
        'input:send input (tap|key|scroll|device)'
        'screenshot:save a PNG screenshot'
        'completions:print shell completions'
        'help:show help'
        'version:show version'
    )
    if (( CURRENT == 2 )); then
        _describe 'command' commands
        return
    fi
    case $words[2] in
        input)
            (( CURRENT == 3 )) && compadd {INPUT_ACTIONS}
            ;;
        connect)
            _arguments '--transport[transport]:transport:({TRANSPORTS})' '--port[port]:port:' '--json[machine-readable output]'
            ;;
        completions)
            (( CURRENT == 3 )) && compadd bash zsh fish
            ;;
    esac
}}
compdef _openmirror openmirror
"#
    )
}

fn fish() -> String {
    format!(
        r#"complete -c openmirror -n "__fish_use_subcommand" -a "connect" -d "Start an encrypted session"
complete -c openmirror -n "__fish_use_subcommand" -a "disconnect" -d "End the active session"
complete -c openmirror -n "__fish_use_subcommand" -a "status" -d "Show session status"
complete -c openmirror -n "__fish_use_subcommand" -a "trust" -d "Confirm the session SAS"
complete -c openmirror -n "__fish_use_subcommand" -a "input" -d "Send input"
complete -c openmirror -n "__fish_use_subcommand" -a "screenshot" -d "Save a PNG screenshot"
complete -c openmirror -n "__fish_use_subcommand" -a "completions" -d "Print shell completions"
complete -c openmirror -n "__fish_seen_subcommand_from input" -a "{INPUT_ACTIONS}"
complete -c openmirror -n "__fish_seen_subcommand_from connect" -l transport -a "{TRANSPORTS}" -d "Transport"
complete -c openmirror -n "__fish_seen_subcommand_from connect" -l port -d "Port"
complete -c openmirror -l json -d "Machine-readable output"
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_mention_core_commands_and_flags() {
        let bash = script(Shell::Bash);
        for needle in [
            "connect",
            "disconnect",
            "status",
            "trust",
            "input",
            "tap",
            "key",
            "scroll",
            "device",
            "screenshot",
            "completions",
            "--json",
            "--transport",
        ] {
            assert!(bash.contains(needle), "bash completion missing {needle}");
        }
        let zsh = script(Shell::Zsh);
        assert!(zsh.contains("#compdef openmirror"));
        assert!(zsh.contains("connect"));
        let fish = script(Shell::Fish);
        assert!(fish.contains("complete -c openmirror"));
        assert!(fish.contains("screenshot"));
    }
}
