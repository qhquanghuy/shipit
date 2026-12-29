use std::path::{Path, PathBuf};

use crate::edge::check_env::under_recheck;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_place::canonical;
use crate::edge::home::settings_file;
use crate::edge::projectfiles::path_exists;
use crate::pure::failure::Failure;
use crate::pure::personal::{
    Applied, Personal, Picked, ProjectPart, apply, layer_for, parse_personal, personal_line,
    skipped_line,
};
use crate::pure::rules::invalid;
use crate::pure::setup::{Setup, toml_table};

// The person's file, held against one project's setup: to apply it cannot fail any more.
pub(crate) struct Fitted {
    file: PathBuf,
    picked: Picked,
}

// The setup in use and the lines of `shipit setup`: each skipped model, then the keys the file
// changed; `label` names the team's setup.
pub(crate) fn with_personal(
    git: &Git,
    setup: Setup,
    label: &str,
) -> Result<(Setup, Vec<String>), Failure> {
    let Some(Fitted { file, picked }) = fitted(git, &setup)? else {
        return Ok((setup, Vec::new()));
    };
    let Applied { setup, keys } = apply(setup, &picked.layer);
    let lines = picked
        .skipped
        .iter()
        .map(|(role, model)| skipped_line(&file, *role, model))
        .chain(personal_line(&file, &keys, label))
        .collect();
    Ok((setup, lines))
}

// For the readers of a value the file sets: they skip the same models without a word, so a
// hook's output does not change.
pub(crate) fn in_use(git: &Git, setup: Setup) -> Result<Setup, Failure> {
    let mine = fitted(git, &setup)?;
    Ok(applied(setup, mine.as_ref()))
}

pub(crate) fn applied(setup: Setup, mine: Option<&Fitted>) -> Setup {
    match mine {
        Some(mine) => apply(setup, &mine.picked.layer).setup,
        None => setup,
    }
}

// None where there is no file to read.
pub(crate) fn fitted(git: &Git, setup: &Setup) -> Result<Option<Fitted>, Failure> {
    // CI never reads a personal file.
    if under_recheck() {
        return Ok(None);
    }
    let Some(file) = settings_file().filter(|file| path_exists(file)) else {
        return Ok(None);
    };
    let shown = file.display().to_string();
    let table = toml_table(read_text(&file)?.as_bytes())
        .map_err(|why| Failure::usage(format!("{shown} is not valid TOML: {why}")))?;
    let personal =
        parse_personal(&table).map_err(|problems| Failure::usage(invalid(&shown, &problems)))?;
    // Only a file with a project part asks git for the main working copy.
    let picked = if personal.projects.is_empty() {
        layer_for(&personal, &file, Path::new(""), setup)
    } else {
        // A symlinked folder is the same project, as for goals.
        let personal = Personal {
            projects: personal
                .projects
                .into_iter()
                .map(|part| ProjectPart {
                    path: canonical(&part.path),
                    ..part
                })
                .collect(),
            ..personal
        };
        layer_for(&personal, &file, &canonical(&git.main_top()?), setup)
    }
    .map_err(Failure::usage)?;
    Ok(Some(Fitted { file, picked }))
}
