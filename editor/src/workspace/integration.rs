//! Shell integration: small scripts that make zsh, bash and fish report each
//! command's steps (OSC 133), injected at spawn without touching the user's
//! startup files.
//!
//! | Mark | Sent | Meaning |
//! |---|---|---|
//! | `133;D;<status>` | before the next prompt | the command ended |
//! | `133;A` | before the prompt is drawn | a prompt starts (libghostty starts a fresh line) |
//! | `133;B` | after the prompt is drawn | the line editor reads input |
//! | `133;C;cmdline_url=<command>` | when a command runs | its output follows |
//! | `7;file://<host><dir>` | before each prompt | the working directory |
//!
//! Each shell also binds [`CLEAR_LINE`] to "kill the whole line", so the
//! input editor can clear whatever was typed ahead into the shell before
//! it sends a command.
//!
//! How each shell is started:
//! - zsh: `ZDOTDIR` points at a directory whose `.zshenv` restores the
//!   user's `ZDOTDIR`, runs their `.zshenv`, then installs the hooks; zsh
//!   then reads the user's other startup files as usual.
//! - bash: `--rcfile` runs a file that runs the startup files bash would
//!   have run (the login ones when asked for a login shell), then installs
//!   the hooks.
//! - fish: `--init-command` sources the hooks after fish read its
//!   configuration. The tests cover zsh and bash; nothing tests fish yet.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The key sequence each integrated shell binds to "kill the whole line".
/// A private CSI sequence no keyboard sends.
pub const CLEAR_LINE: &[u8] = b"\x1b[5800~";

/// A shell the integration knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    Zsh,
    Bash,
    Fish,
}

impl Shell {
    /// The shell a program is, by its file name.
    pub fn of(program: &Path) -> Option<Shell> {
        let name = program.file_name()?.to_str()?.trim_start_matches('-');
        match name {
            "zsh" => Some(Shell::Zsh),
            "bash" => Some(Shell::Bash),
            "fish" => Some(Shell::Fish),
            _ => None,
        }
    }
}

const ZSHENV: &str = r#"# Secant shell integration (zsh): put the user's ZDOTDIR back, run their
# .zshenv, then install the hooks in interactive shells. zsh goes on to
# read the user's other startup files from their own ZDOTDIR.
if [[ -n ${SECANT_USER_ZDOTDIR+x} ]]; then
  builtin export ZDOTDIR=$SECANT_USER_ZDOTDIR
else
  builtin unset ZDOTDIR
fi
builtin typeset -g __secant_hooks=$SECANT_INTEGRATION
builtin unset SECANT_USER_ZDOTDIR SECANT_INTEGRATION
[[ -r ${ZDOTDIR:-$HOME}/.zshenv ]] && builtin source ${ZDOTDIR:-$HOME}/.zshenv
if [[ -o interactive && -r $__secant_hooks ]]; then
  builtin source $__secant_hooks
fi
builtin unset __secant_hooks
"#;

const ZSH_HOOKS: &str = r#"# Secant shell integration (zsh): report each command's steps (OSC 133).
builtin typeset -gi __secant_ran=0

# First precmd hook: the command's status, then a new prompt.
__secant_precmd() {
  builtin local st=$?
  if (( __secant_ran )); then
    builtin printf '\e]133;D;%d\a' $st
    __secant_ran=0
  fi
  builtin local REPLY
  __secant_url $PWD
  builtin printf '\e]7;file://%s%s\a' ${HOST} $REPLY
  builtin printf '\e]133;A\a'
  # Pasted commands drawn plainly, not highlighted.
  zle_highlight=(${zle_highlight:#paste:*} paste:none)
  (( __secant_zle )) || __secant_zle_setup
}

# The line editor is not loaded while .zshenv runs: set it up at the
# first prompt.
builtin typeset -gi __secant_zle=0
__secant_zle_setup() {
  __secant_zle=1
  builtin zle -N __secant_line_init
  builtin autoload -Uz add-zle-hook-widget && add-zle-hook-widget line-init __secant_line_init
  builtin local map
  for map in emacs viins vicmd; do
    builtin bindkey -M $map '\e[5800~' kill-whole-line
  done
}

__secant_preexec() {
  __secant_ran=1
  # Stay the first precmd hook, whatever startup files added since.
  precmd_functions=(__secant_precmd ${precmd_functions:#__secant_precmd})
  builtin local REPLY
  __secant_url "$1"
  builtin printf '\e]133;C;cmdline_url=%s\a' $REPLY
}

# Percent-encode $1 byte by byte into REPLY.
__secant_url() {
  builtin emulate -L zsh
  builtin setopt localoptions nomultibyte
  builtin local s=$1 out= c hex
  builtin integer i
  for (( i = 1; i <= $#s; i++ )); do
    c=$s[i]
    if [[ $c == [A-Za-z0-9._~/-] ]]; then
      out+=$c
    else
      builtin printf -v hex '%%%02X' $(( #c & 255 ))
      out+=$hex
    fi
  done
  REPLY=$out
}

# The line editor starts: the prompt is drawn.
__secant_line_init() {
  builtin printf '\e]133;B\a'
}

precmd_functions=(__secant_precmd ${precmd_functions:#__secant_precmd})
preexec_functions+=(__secant_preexec)
"#;

const BASHRC: &str = r#"# Secant shell integration (bash): run the startup files bash would have
# run, then install the hooks.
if [[ -n ${SECANT_LOGIN:-} ]]; then
  builtin unset SECANT_LOGIN
  [[ -r /etc/profile ]] && builtin source /etc/profile
  for __secant_f in ~/.bash_profile ~/.bash_login ~/.profile; do
    if [[ -r $__secant_f ]]; then builtin source "$__secant_f"; break; fi
  done
  builtin unset __secant_f
else
  [[ -r ~/.bashrc ]] && builtin source ~/.bashrc
fi

__secant_ran=0
__secant_at_prompt=0

# First in PROMPT_COMMAND: the command's status, then a new prompt.
__secant_status() {
  local st=$?
  if [[ $__secant_ran == 1 ]]; then
    builtin printf '\e]133;D;%d\a' "$st"
    __secant_ran=0
  fi
  local REPLY
  __secant_url "$PWD"
  builtin printf '\e]7;file://%s%s\a' "${HOSTNAME}" "$REPLY"
  builtin printf '\e]133;A\a'
  return $st
}

# Percent-encode $1 byte by byte into REPLY.
__secant_url() {
  local LC_ALL=C s=$1 out= c i
  for (( i = 0; i < ${#s}; i++ )); do
    c=${s:i:1}
    case $c in
      [A-Za-z0-9._~/-]) out+=$c ;;
      # bash 3.2 reads bytes above 127 as negative: keep the low byte.
      *) builtin printf -v c '%02X' "'$c"; out+=%${c: -2} ;;
    esac
  done
  REPLY=$out
}

# Last in PROMPT_COMMAND: the prompt ends with the input mark.
__secant_ready() {
  local st=$?
  if [[ $PS1 != *'133;B'* ]]; then
    PS1="$PS1"'\[\e]133;B\a\]'
  fi
  __secant_at_prompt=1
  return $st
}

# Runs before every simple command: the first one after a prompt is the
# command line starting.
__secant_debug() {
  [[ $__secant_at_prompt == 1 ]] || return 0
  __secant_at_prompt=0
  # An empty line: the prompt comes back without a command.
  [[ $BASH_COMMAND == __secant_status* ]] && return 0
  __secant_ran=1
  builtin printf '\e]133;C\a'
}

if [[ "$(builtin declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
  PROMPT_COMMAND=(__secant_status "${PROMPT_COMMAND[@]}" __secant_ready)
else
  PROMPT_COMMAND="__secant_status${PROMPT_COMMAND:+;$PROMPT_COMMAND};__secant_ready"
fi
builtin trap '__secant_debug' DEBUG
builtin bind -m emacs '"\e[5800~": kill-whole-line'
builtin bind -m vi-insert '"\e[5800~": kill-whole-line'
"#;

const FISH_HOOKS: &str = r#"# Secant shell integration (fish): report each command's steps (OSC 133).
function __secant_postexec --on-event fish_postexec
    printf '\e]133;D;%d\a' $status
end
function __secant_prompt_start --on-event fish_prompt
    printf '\e]7;file://%s%s\a' (hostname) (string escape --style=url -- $PWD)
    printf '\e]133;A\a'
end
function __secant_preexec --on-event fish_preexec
    printf '\e]133;C;cmdline_url=%s\a' (string escape --style=url -- $argv[1])
end
if functions -q fish_prompt
    functions -c fish_prompt __secant_user_prompt
    function fish_prompt
        __secant_user_prompt
        printf '\e]133;B\a'
    end
end
bind \e\[5800\~ kill-whole-line 2>/dev/null
"#;

/// The files an integrated shell reads at startup. They are removed when
/// this is dropped; keep it alive until the shell has started (the session
/// keeps it for the shell's life).
#[derive(Debug)]
pub struct ShellIntegration {
    dir: PathBuf,
    shell: Shell,
}

impl ShellIntegration {
    /// Write the integration for `shell` to a fresh private directory.
    pub fn new(shell: Shell) -> io::Result<ShellIntegration> {
        let dir = private_dir()?;
        let integration = ShellIntegration { dir, shell };
        match shell {
            Shell::Zsh => {
                let zdotdir = integration.dir.join("zsh");
                fs::create_dir(&zdotdir)?;
                fs::write(zdotdir.join(".zshenv"), ZSHENV)?;
                fs::write(integration.dir.join("secant.zsh"), ZSH_HOOKS)?;
            }
            Shell::Bash => fs::write(integration.dir.join("secant.bash"), BASHRC)?,
            Shell::Fish => fs::write(integration.dir.join("secant.fish"), FISH_HOOKS)?,
        }
        Ok(integration)
    }

    pub fn shell(&self) -> Shell {
        self.shell
    }

    /// A command that starts `program` (this integration's shell) with the
    /// integration, as a login shell when `login`.
    pub fn command(&self, program: &Path, login: bool) -> Command {
        let mut command = Command::new(program);
        match self.shell {
            Shell::Zsh => {
                if login {
                    command.arg("-l");
                }
                if let Some(user) = std::env::var_os("ZDOTDIR") {
                    command.env("SECANT_USER_ZDOTDIR", user);
                }
                command.env("ZDOTDIR", self.dir.join("zsh")).env("SECANT_INTEGRATION", self.dir.join("secant.zsh"));
            }
            Shell::Bash => {
                if login {
                    command.env("SECANT_LOGIN", "1");
                }
                command.arg("--rcfile").arg(self.dir.join("secant.bash")).arg("-i");
            }
            Shell::Fish => {
                if login {
                    command.arg("-l");
                }
                let source = format!("source {}", fish_quote(&self.dir.join("secant.fish")));
                command.arg("--init-command").arg(source);
            }
        }
        command
    }
}

impl Drop for ShellIntegration {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// The user's shell (`$SHELL`), or zsh.
pub fn user_shell() -> PathBuf {
    std::env::var_os("SHELL").filter(|s| !s.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/bin/zsh"))
}

/// A command for `program`: with the integration when it is a shell this
/// module knows, else the program as is (blocks then never appear and the
/// pane stays one raw terminal).
pub fn shell_command(program: &Path, login: bool) -> io::Result<(Command, Option<ShellIntegration>)> {
    match Shell::of(program) {
        Some(shell) => {
            let integration = ShellIntegration::new(shell)?;
            Ok((integration.command(program, login), Some(integration)))
        }
        None => Ok((Command::new(program), None)),
    }
}

fn fish_quote(path: &Path) -> String {
    let s = path.to_string_lossy();
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn private_dir() -> io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let base = std::env::temp_dir();
    for _ in 0..16 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let name = format!("secant-shell-{}-{}-{nanos}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let dir = base.join(OsStr::new(&name));
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free directory for the shell integration"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_are_known_by_name() {
        assert_eq!(Shell::of(Path::new("/bin/zsh")), Some(Shell::Zsh));
        assert_eq!(Shell::of(Path::new("-bash")), Some(Shell::Bash));
        assert_eq!(Shell::of(Path::new("/opt/homebrew/bin/fish")), Some(Shell::Fish));
        assert_eq!(Shell::of(Path::new("/usr/bin/python3")), None);
    }

    #[test]
    fn the_files_go_away_with_the_integration() {
        let integration = ShellIntegration::new(Shell::Zsh).unwrap();
        let dir = integration.dir.clone();
        assert!(dir.join("zsh/.zshenv").is_file());
        drop(integration);
        assert!(!dir.exists());
    }
}
