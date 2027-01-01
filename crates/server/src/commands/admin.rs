//! The `admin` command: the admin panel's user name and password, and the way back in for
//! one whose own list of addresses shut them out. Both write the panel's file in the save
//! folder, which a game that is running reads at once.

use std::io::{BufRead, IsTerminal, Write};

use crate::commands::{flags, run};

enum Act {
    SetPassword,
    AllowAnyAddress,
}

/// What the command was asked for.
pub struct Asked {
    act: Act,
    config: Option<String>,
    save: Option<String>,
}

pub fn parse(args: &[String]) -> Result<Asked, String> {
    let (act, rest) = args
        .split_first()
        .ok_or("`admin` needs `set-password` or `allow-any-address`")?;
    let act = match act.as_str() {
        "set-password" => Act::SetPassword,
        "allow-any-address" => Act::AllowAnyAddress,
        other => return Err(format!("`admin` does not know `{other}`")),
    };
    let (mut config, mut save) = (None, None);
    let mut rest = rest.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--config" => config = Some(flags::value(&mut rest, arg, "a file")?),
            "--save" => save = Some(flags::value(&mut rest, arg, "a folder")?),
            other if other.starts_with('-') => return Err(format!("unknown option `{other}`")),
            // A password on a command line is in the shell's history and the list of
            // processes, so nothing is read from there, nor repeated.
            _ => {
                return Err(
                    "`admin` takes no user name or password as arguments: it asks for them"
                        .to_owned(),
                )
            }
        }
    }
    Ok(Asked { act, config, save })
}

pub fn run(asked: &Asked) -> Result<(), String> {
    let file = run::admin_file(asked.config.as_deref(), asked.save.as_deref())?;
    let save = &file.save;
    match asked.act {
        Act::SetPassword => {
            placewright_native::files::make_folder(save)?;
            let (name, password) = ask(placewright_admin::name_now(save)?)?;
            placewright_admin::set_password(save, &name, &password)?;
            eprintln!(
                "The admin panel's password is set, and every session is ended. It is kept in \
                 `{}`.",
                save.display()
            );
            match &file.off_in {
                Some(config) => eprintln!(
                    "The admin panel is turned off: set admin-panel = true in `{}`, or take the \
                     line out, and start the game again.",
                    config.display()
                ),
                None => eprintln!("A game that is running takes it up at once."),
            }
        }
        Act::AllowAnyAddress => {
            let words = match placewright_admin::allow_any_address(save)? {
                true => "The admin panel may be used from any address again.",
                false => "The admin panel could be used from any address already.",
            };
            eprintln!("{words} Its file is in `{}`.", save.display());
        }
    }
    Ok(())
}

/// The user name and the password: asked for at the terminal, where the password does not
/// show, or else a line of input each. `now` is the user name there is.
fn ask(now: Option<String>) -> Result<(String, String), String> {
    let failed = |error: std::io::Error| format!("cannot read what is typed: {error}");
    let input = std::io::stdin();
    let line = || {
        let mut line = String::new();
        input.lock().read_line(&mut line).map_err(failed)?;
        // Windows' own shell may begin what it pipes with a byte order mark.
        let line = line.trim_start_matches('\u{feff}');
        Ok::<_, String>(line.trim_end_matches(['\r', '\n']).to_owned())
    };
    if !input.is_terminal() {
        return Ok((line()?, line()?));
    }
    let usual = now.as_deref().unwrap_or("admin");
    eprint!("Username [{usual}]: ");
    let _ = std::io::stderr().flush();
    let typed = line()?;
    let name = match typed.trim() {
        "" => usual.to_owned(),
        typed => typed.to_owned(),
    };
    let password =
        rpassword::prompt_password("Password, 14 characters or more: ").map_err(failed)?;
    let again = rpassword::prompt_password("The same again: ").map_err(failed)?;
    if password != again {
        return Err("those are not the same, so nothing is changed".to_owned());
    }
    Ok((name, password))
}
