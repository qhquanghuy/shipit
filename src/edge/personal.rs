use std::path::{Path, PathBuf};

use crate::edge::check_env::under_recheck;
use crate::edge::files::read_text;
use crate::edge::git::Git;
use crate::edge::goal_place::canonical;
use crate::edge::home::settings_file;
use crate::edge::projectfiles::path_exists;
use crate::pure::failure::Failure;
use crate::pure::model_order::Choice;
use crate::pure::personal::{
    Applied, Personal, ProjectPart, RoleKey, apply, layer_for, parse_personal, personal_line,
    skipped_line,
};
use crate::pure::rules::invalid;
use crate::pure::setup::{Setup, toml_table};

struct Read {
    setup: Setup,
    file: Option<PathBuf>,
    skipped: Vec<(RoleKey, Choice)>,
    keys: Vec<String>,
}

// The setup in use and the lines of `shipit setup`: each skipped model, then the keys the file
// changed; `label` names the team's setup.
pub(crate) fn with_personal(
    git: &Git,
    setup: Setup,
    label: &str,
) -> Result<(Setup, Vec<String>), Failure> {
    let read = read(git, setup)?;
    let lines = match &read.file {
        None => Vec::new(),
        Some(file) => read
            .skipped
            .iter()
            .map(|(role, model)| skipped_line(file, *role, model))
            .chain(personal_line(file, &read.keys, label))
            .collect(),
    };
    Ok((read.setup, lines))
}

// For the readers of a value the file sets: they skip the same models without a word, so a
// hook's output does not change.
pub(crate) fn in_use(git: &Git, setup: Setup) -> Result<Setup, Failure> {
    Ok(read(git, setup)?.setup)
}

fn read(git: &Git, setup: Setup) -> Result<Read, Failure> {
    let as_it_is = |setup| Read {
        setup,
        file: None,
        skipped: Vec::new(),
        keys: Vec::new(),
    };
    // CI never reads a personal file.
    if under_recheck() {
        return Ok(as_it_is(setup));
    }
    let Some(file) = settings_file().filter(|file| path_exists(file)) else {
        return Ok(as_it_is(setup));
    };
    let shown = file.display().to_string();
    let table = toml_table(read_text(&file)?.as_bytes())
        .map_err(|why| Failure::usage(format!("{shown} is not valid TOML: {why}")))?;
    let personal =
        parse_personal(&table).map_err(|problems| Failure::usage(invalid(&shown, &problems)))?;
    // Only a file with a project part asks git for the main working copy.
    let picked = if personal.projects.is_empty() {
        layer_for(&personal, &file, Path::new(""), &setup)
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
        layer_for(&personal, &file, &canonical(&git.main_top()?), &setup)
    }
    .map_err(Failure::usage)?;
    let Applied { setup, keys } = apply(setup, &picked.layer);
    Ok(Read {
        setup,
        file: Some(file),
        skipped: picked.skipped,
        keys,
    })
}
