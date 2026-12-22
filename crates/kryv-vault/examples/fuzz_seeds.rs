//! Writes valid vaults with fake data, for the `backup` fuzz target to start from:
//! `fuzz_seeds FOLDER`.

use std::error::Error;
use std::path::PathBuf;
use std::{env, fs};

use kryv_crypto::KdfParams;
use kryv_vault::{EnvFileData, LockedVault, ProjectData, VariableData};
use secrecy::SecretString;

fn main() -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(env::args_os().nth(1).ok_or("expected a folder")?);
    fs::create_dir_all(&folder)?;
    let [closed, empty, full] = ["vault", "empty-backup", "backup"].map(|name| folder.join(name));
    // So that running it again replaces them.
    for seed in [&closed, &empty, &full] {
        if seed.exists() {
            fs::remove_file(seed)?;
        }
    }

    let password = SecretString::from("not-a-real-password");
    let (mut vault, _) = LockedVault::create_with_params(&closed, &password, &KdfParams::floor()?)?;
    vault.export(&empty)?;
    let project = vault.projects().create(ProjectData {
        name: "shop".into(),
        remote: Some("github.com/acme/shop".into()),
        root_commit: None,
        notes: None,
        delivery: Default::default(),
    })?;
    let file = vault.env_files().create(
        project.id,
        EnvFileData {
            path: ".env".into(),
            environment: "local".into(),
            layout: None,
        },
    )?;
    let variable = |value: &str| VariableData {
        key: "API_TOKEN".into(),
        value: SecretString::from(value),
        description: None,
        is_secret: true,
    };
    let stored = vault.variables().create(file.id, variable("fake-1"))?;
    vault.variables().update(stored.id, 1, variable("fake-2"))?;
    vault.export(&full)?;
    // Closing it moves everything into the file.
    drop(vault);

    for seed in [closed, empty, full] {
        // A copy, because opening a backup changes its header.
        let copy = tempfile::tempdir()?;
        let path = copy.path().join("seed");
        fs::copy(seed, &path)?;
        let vault = LockedVault::open(&path)?;
        vault.unlock(&password).map_err(|failure| failure.error)?;
    }
    Ok(())
}
