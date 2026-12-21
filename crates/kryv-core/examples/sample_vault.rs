//! Leaves a vault with fake data in a given state, for the test of the installer:
//! `sample_vault FOLDER locked|unlocked|interrupted`. An existing vault is only locked or
//! unlocked.

use std::error::Error;
use std::path::PathBuf;
use std::{env, fs, process};

use kryv_core::{Credential, Kryv, SystemStore};
use secrecy::SecretString;

fn main() -> Result<(), Box<dyn Error>> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let [folder, state] = arguments.as_slice() else {
        return Err("expected a folder and a state".into());
    };
    let home = PathBuf::from(folder);
    let kryv = Kryv::new(home.clone(), Box::new(SystemStore));
    let password = SecretString::from("fake plum tractor umbrella");
    if !kryv.exists()? {
        kryv.init(&password)?;
        kryv.unlock(Credential::Password(&password))?;
        save(&kryv, "DATABASE_URL=postgres://fake:fake@localhost/shop\n")?;
    }
    match state.as_str() {
        "locked" => kryv.lock()?,
        "unlocked" => kryv.unlock(Credential::Password(&password))?,
        "interrupted" => {
            let _open = kryv.open()?;
            save(&kryv, "DATABASE_URL=changed-just-before-the-crash\n")?;
            // Ends without closing the vault, so the change stays in the write-ahead log.
            process::exit(0);
        }
        _ => return Err("unknown state".into()),
    }
    Ok(())
}

fn save(kryv: &Kryv, text: &str) -> Result<(), Box<dyn Error>> {
    let folder = env::temp_dir().join(format!("kryv-sample-{}", process::id()));
    fs::create_dir_all(&folder)?;
    fs::write(folder.join(".env"), text)?;
    let mut workspace = kryv.open()?;
    let project = match workspace.list_projects()?.into_iter().next() {
        Some((project, _)) => project,
        None => {
            let found = workspace.detect(&folder)?;
            workspace.add_project(&found, Some("shop"))?
        }
    };
    let plan = workspace.plan_push(&folder, project.id, &[], false, true)?;
    workspace.push(&plan)?;
    fs::remove_dir_all(&folder)?;
    Ok(())
}
