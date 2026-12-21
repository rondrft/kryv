//! Fills a new vault with fake projects and prints how long the usual operations take:
//! `scale_vault HOME FOLDERS PROJECTS VARIABLES`. Each project gets a folder in FOLDERS. The
//! vault is left unlocked, so that the application opens it straight away.

#![allow(clippy::print_stdout)]

use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::{env, fs};

use kryv_core::{Credential, Kryv, SystemStore};
use secrecy::SecretString;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [home, folders, projects, variables] = arguments.as_slice() else {
        return Err("expected a home, a folder for projects, and two counts".into());
    };
    let (projects, variables): (usize, usize) = (projects.parse()?, variables.parse()?);
    let kryv = Kryv::new(PathBuf::from(home), Box::new(SystemStore));
    let password = SecretString::from("fake plum tractor umbrella");
    time("create the vault", || kryv.init(&password).map(drop))?;
    time("unlock", || kryv.unlock(Credential::Password(&password)))?;

    let per_project = variables.div_ceil(projects);
    let start = Instant::now();
    let mut workspace = kryv.open()?;
    let mut folders_made = Vec::new();
    for number in 0..projects {
        let folder = Path::new(folders).join(format!("project-{number:03}"));
        fs::create_dir_all(&folder)?;
        let mut text = String::new();
        for key in 0..per_project {
            writeln!(
                text,
                "# Fake setting {key}\nFAKE_KEY_{key}=fake-value-{number}-{key}"
            )?;
        }
        fs::write(folder.join(".env"), text)?;
        let found = workspace.detect(&folder)?;
        let project = workspace.add_project(&found, None)?;
        let plan = workspace.plan_push(&folder, project.id, &[], false, true)?;
        workspace.push(&plan)?;
        folders_made.push((folder, project.id));
    }
    report("add and push every project", start);
    drop(workspace);

    time("open the vault", || kryv.open().map(drop))?;
    let mut workspace = kryv.open()?;
    time("list the projects", || workspace.list_projects().map(drop))?;
    time("summaries of every project", || {
        workspace.summaries().map(drop)
    })?;
    let (folder, id) = folders_made.last().ok_or("no projects")?;
    time("detail of one project", || workspace.detail(*id).map(drop))?;
    fs::remove_file(folder.join(".env"))?;
    time("pull one project", || {
        workspace.pull(folder, *id, &[], false).map(drop)
    })?;
    let backup = Path::new(folders).join("scale.kryv");
    time("export", || workspace.export(&backup))?;
    Ok(())
}

fn time<T, E: Error + 'static>(
    what: &str,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, Box<dyn Error>> {
    let start = Instant::now();
    let result = run()?;
    report(what, start);
    Ok(result)
}

fn report(what: &str, start: Instant) {
    println!("{what}: {} ms", start.elapsed().as_millis());
}
