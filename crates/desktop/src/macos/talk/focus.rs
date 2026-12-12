use super::super::{Result, numbers::apple_script, text::Accessibility};
use carry_agent::{request::Focus, text::Form};
use carry_desktop::{
    speech::{hints as short, table_hints},
    talk::{files, selection},
};
use objc2_app_kit::NSWorkspace;
use std::{env, fs, path::PathBuf};

const SEPARATOR: char = '\u{1f}';
const SCRIPT: &str = r#"tell application id "com.apple.Numbers"
    if (count of documents) is 0 then return ""
    tell active sheet of front document
        repeat with candidate in tables
            set grid to contents of candidate
            set chosen to missing value
            try
                set chosen to name of selection range of grid
            end try
            if chosen is not missing value then
                tell grid
                    set across to column count
                    set flat to value of every cell
                    set tableName to name
                end tell
                set texts to {}
                repeat with entry in flat
                    if contents of entry is missing value then
                        set end of texts to ""
                    else
                        set end of texts to (contents of entry) as text
                    end if
                end repeat
                set AppleScript's text item delimiters to (character id 31)
                return tableName & (character id 31) & chosen & (character id 31) & across & (character id 31) & (texts as text)
            end if
        end repeat
    end tell
    return ""
end tell"#;

const FINDER: &str = r#"tell application "Finder"
    set picked to selection
    set out to ""
    repeat with entry in picked
        set out to out & (POSIX path of (entry as alias)) & linefeed
    end repeat
    return out
end tell"#;

fn finder() -> Result<Option<Focus>> {
    let reply = apple_script(FINDER).map_err(|reason| format!("Finder focus failed: {reason}"))?;
    let picked = reply
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let root = env::var_os("CARRY_FILE_ROOT")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)
        .ok_or("Set CARRY_FILE_ROOT to the folder Carry may move files in")?;
    let real = fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
    Ok(files(&real, &picked).or_else(|| files(&root, &picked)))
}

pub(in crate::macos) fn front_app() -> Option<String> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .and_then(|app| app.localizedName())
        .map(|name| name.to_string())
}

type Grid = (String, String, Vec<Vec<String>>);

fn grid() -> Result<Option<Grid>> {
    let reply = apple_script(SCRIPT).map_err(|reason| format!("Numbers focus failed: {reason}"))?;
    let mut parts = reply.split(SEPARATOR);
    let (Some(table), Some(range), Some(across)) = (parts.next(), parts.next(), parts.next())
    else {
        return Ok(None);
    };
    let across: usize = across.parse()?;
    if across == 0 {
        return Ok(None);
    }
    let cells = parts.map(str::to_owned).collect::<Vec<_>>();
    let grid = cells
        .chunks(across)
        .map(<[String]>::to_vec)
        .collect::<Vec<_>>();
    Ok(Some((table.to_owned(), range.to_owned(), grid)))
}

fn numbers() -> Result<Option<Focus>> {
    let Some((table, range, grid)) = grid()? else {
        return Ok(None);
    };
    let Some((rows, column)) = selection(&grid, &range) else {
        return Ok(None);
    };
    Ok(Some(Focus::Table {
        app: "Numbers".into(),
        table,
        columns: grid[0].clone(),
        rows,
        column,
    }))
}

pub(in crate::macos) fn hints() -> Result<Vec<String>> {
    let Some(app) = front_app() else {
        return Ok(Vec::new());
    };
    if app == "Numbers" {
        return Ok(grid()?
            .map(|(_, range, grid)| table_hints(&grid, &range))
            .unwrap_or_default());
    }
    let slots = Form::slots(&mut Accessibility::of(Some(&app))?)?;
    Ok(short(
        slots
            .iter()
            .filter(|slot| !slot.secure)
            .flat_map(|slot| [&slot.label, &slot.value]),
    ))
}

pub(in crate::macos) fn focus() -> Result<Option<Focus>> {
    let Some(app) = front_app() else {
        return Ok(None);
    };
    if app == "Numbers" {
        return numbers();
    }
    if app == "Finder" {
        return finder();
    }
    let labels = Form::slots(&mut Accessibility::of(Some(&app))?)?
        .into_iter()
        .filter(|slot| !slot.secure)
        .map(|slot| slot.label)
        .collect::<Vec<_>>();
    Ok((!labels.is_empty()).then_some(Focus::Form {
        app,
        labels,
        field: None,
    }))
}
