//! The files that run the services in containers (compose, Traefik, Garage, the image), written by the
//! "Exporter l'infra" button. Service Builder does not start anything itself: it hands the files over.
//!
//! They are meant to sit in the folder of the code export, next to `Cargo.toml`: the image is built from it.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use sb_codegen::GeneratedFile;
use sb_codegen::envs::EnvFile;
use sb_model::{Project, Severity};

pub use sb_codegen::pods::{Link, links, stack_name};

/// The files of the stack, for the project as it is.
pub fn stack_files(project: &Project) -> Vec<GeneratedFile> {
    sb_codegen::pods::files_with(project, &env_file(project))
}

/// What the environment file of the project holds, its values apart: the variables it sets, and the files of the host that
/// one names by an absolute path (`DKIM_PRIVATE_KEY_PATH=/…/dkim.pem`). A container does not see those unless they are
/// mounted: the stack mounts each one at the same path. Nothing when there is no file, or it cannot be read.
pub fn env_file(project: &Project) -> EnvFile {
    let mut env = EnvFile::default();
    let Ok(text) = fs::read_to_string(project.pods.env_file.trim()) else {
        return env;
    };
    for (name, value) in text.lines().filter_map(env_entry) {
        // A colon would be read as the separator of the mount.
        if value.starts_with('/') && !value.contains(':') && Path::new(&value).is_file() {
            env.files.push((name.clone(), value.clone()));
        }
        if !value.is_empty() && !env.names.contains(&name) {
            env.names.push(name);
        }
    }
    env
}

/// The variables of the environment file that nothing in the stack reads, as far as the project tells.
fn unread(project: &Project, env: &EnvFile) -> Vec<String> {
    let project = &project.with_fragments();
    let read: Vec<_> = project
        .services
        .iter()
        .map(|s| sb_codegen::envs::read_by(project, s, env))
        .collect();
    env.names
        .iter()
        .filter(|n| **n != project.pods.traefik.admin_auth_env)
        .filter(|n| !read.iter().any(|names| names.contains(*n)))
        .cloned()
        .collect()
}

/// The name and the value of a `NAME=value` line, as compose reads it: quotes removed, and without the comment that follows
/// a value that has none.
fn env_entry(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    let line = line.strip_prefix("export ").unwrap_or(line);
    if line.starts_with('#') {
        return None;
    }
    let (name, value) = line.split_once('=')?;
    let (name, value) = (name.trim(), value.trim());
    // A line inside a value of several lines (a PEM key) is not one.
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    for quote in ['"', '\''] {
        if let Some(rest) = value.strip_prefix(quote) {
            // Without its end on the line, the value goes on after it.
            let inside = rest.split_once(quote).map_or(rest, |(inside, _)| inside);
            return Some((name.to_string(), inside.to_string()));
        }
    }
    let value = value.split_once(" #").map_or(value, |(before, _)| before);
    Some((name.to_string(), value.trim_end().to_string()))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InfraReport {
    pub dir: String,
    /// Every file of the stack, by its path in `dir`.
    pub files: Vec<String>,
    /// The files edited by hand that were not replaced; the new content of each is in `<file>.sb-new`.
    pub kept: Vec<String>,
    /// The variables of the environment file that no service was found to read: none of them is given to a container.
    pub unread: Vec<String>,
}

/// What was written into a folder, by path: the digest of the last content generated for each file. It tells a
/// file Service Builder wrote from one edited by hand since.
const RECORD: &str = ".sb-infra.json";

/// FNV-1a, 64 bits: the same from one version of the compiler to the next.
fn digest(content: &str) -> String {
    let hash = content.bytes().fold(0xcbf29ce484222325u64, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}

fn write_file(target: &Path, content: &str) -> Result<(), String> {
    let write = || {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(target, content)
    };
    write().map_err(|e| format!("cannot write {}: {e}", target.display()))
}

/// Writes the files of the stack into `dir`. A file whose content did not change is left alone (its date is what
/// tells cargo, in the build image, that there is nothing to compile again). A file edited by hand (or that no
/// record says Service Builder wrote) is kept: what would replace it goes to `<file>.sb-new`. With `overwrite` it
/// is replaced, after a copy to `<file>.sb-old`.
pub fn export_infra(project: &Project, dir: &Path, overwrite: bool) -> Result<InfraReport, String> {
    let errors = sb_codegen::diagnose(project)
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    if errors > 0 {
        return Err(format!(
            "the project has {errors} error(s), fix them before exporting the infrastructure"
        ));
    }
    let files = stack_files(project);
    if project.uses_garage() {
        garage_secrets(dir)?;
    }
    let mut record: BTreeMap<String, String> = fs::read_to_string(dir.join(RECORD))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let mut kept = vec![];
    for f in &files {
        let target = dir.join(&f.path);
        let proposed = dir.join(format!("{}.sb-new", f.path));
        let new = digest(&f.content);
        let last = record.insert(f.path.clone(), new.clone());
        // A file that is not text was not written here: it is edited by hand too.
        let current = target
            .exists()
            .then(|| fs::read(&target).map(|b| String::from_utf8_lossy(&b).into_owned()))
            .transpose()
            .map_err(|e| format!("cannot read {}: {e}", target.display()))?;
        if current.as_deref() != Some(f.content.as_str()) {
            let edited = current
                .as_deref()
                .is_some_and(|c| last.as_deref() != Some(digest(c).as_str()));
            if edited && !overwrite {
                // Nothing new since the last export: the proposal stands, or was merged and removed.
                if last.as_deref() != Some(new.as_str()) {
                    write_file(&proposed, &f.content)?;
                }
                if proposed.exists() {
                    kept.push(f.path.clone());
                }
                continue;
            }
            if edited {
                let old = dir.join(format!("{}.sb-old", f.path));
                fs::copy(&target, &old)
                    .map_err(|e| format!("cannot write {}: {e}", old.display()))?;
            }
            write_file(&target, &f.content)?;
        }
        // Gone already in most cases.
        let _ = fs::remove_file(proposed);
    }
    let text = serde_json::to_string_pretty(&record).map_err(|e| e.to_string())?;
    write_file(&dir.join(RECORD), &(text + "\n"))?;
    Ok(InfraReport {
        dir: dir.display().to_string(),
        files: files.into_iter().map(|f| f.path).collect(),
        kept,
        unread: unread(project, &env_file(project)),
    })
}

/// `bytes` random bytes in hexadecimal, from the generator of the system.
fn random_hex(bytes: usize) -> Result<String, String> {
    use std::io::Read;
    let mut buffer = vec![0u8; bytes];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buffer))
        .map_err(|e| format!("cannot read /dev/urandom: {e}"))?;
    Ok(buffer.iter().map(|b| format!("{b:02x}")).collect())
}

/// The secrets of Garage, drawn once per stack and kept next to it, out of the project: the secret of the node, and
/// the access key the services reach it with (an identifier and a secret in the form Garage imports). A file that is
/// there is never written again: the key it holds is the one the store knows.
fn garage_secrets(dir: &Path) -> Result<(), String> {
    use sb_codegen::pods::{GARAGE_RPC_ENV, GARAGE_S3_ENV};
    let draw = |path: &str, content: &dyn Fn() -> Result<String, String>| {
        let target = dir.join(path);
        if target.exists() {
            return Ok(());
        }
        let text = content()?;
        let write = || {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            std::io::Write::write_all(&mut options.open(&target)?, text.as_bytes())
        };
        write().map_err(|e| format!("cannot write {}: {e}", target.display()))
    };
    draw(GARAGE_RPC_ENV, &|| {
        Ok(format!("GARAGE_RPC_SECRET={}\n", random_hex(32)?))
    })?;
    draw(GARAGE_S3_ENV, &|| {
        Ok(format!(
            "AWS_ACCESS_KEY_ID=GK{}\nAWS_SECRET_ACCESS_KEY={}\n",
            random_hex(12)?,
            random_hex(32)?
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sb_codegen::pods::{BASE_COMPOSE_FILE, COMPOSE_FILE, DOCKERFILE};
    use sb_model::sample;
    use std::time::Duration;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("sb-infra-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_files_the_environment_file_names_are_mounted() {
        let dir = temp("env");
        fs::create_dir_all(&dir).unwrap();
        let key = dir.join("dkim.pem").display().to_string();
        fs::write(&key, "key").unwrap();
        let env = dir.join(".env");
        fs::write(
            &env,
            format!(
                "# keys\nSMTP_HOST=mailpit   # dev relay\nDKIM_PRIVATE_KEY_PATH={key}    # dev key\n\
                 export COPY=\"{key}\"\nMISSING=/nowhere/key.pem\nFOLDER={}\n",
                dir.display()
            ),
        )
        .unwrap();
        let mut project = sample::showcase();
        project.pods.env_file = env.display().to_string();
        let read = env_file(&project);
        assert_eq!(
            read.names,
            [
                "SMTP_HOST",
                "DKIM_PRIVATE_KEY_PATH",
                "COPY",
                "MISSING",
                "FOLDER"
            ]
        );
        assert_eq!(
            read.files,
            [
                ("DKIM_PRIVATE_KEY_PATH".to_string(), key.clone()),
                ("COPY".to_string(), key.clone())
            ]
        );
        assert_eq!(unread(&project, &read), ["COPY", "MISSING", "FOLDER"]);
        let compose = stack_files(&project)
            .into_iter()
            .find(|f| f.path == COMPOSE_FILE)
            .unwrap()
            .content;
        assert!(
            compose.contains(&format!("- \"{key}:{key}:ro\"")),
            "{compose}"
        );
        // No environment file, or one that cannot be read: nothing is mounted.
        project.pods.env_file = dir.join("absent").display().to_string();
        assert_eq!(env_file(&project), EnvFile::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_infrastructure_is_exported_without_the_code_and_left_alone_when_nothing_changed() {
        let dir = temp("export");
        let mut project = sample::orders();
        project.pods.traefik.enabled = true;
        let report = export_infra(&project, &dir, false).unwrap();
        for path in [
            BASE_COMPOSE_FILE,
            COMPOSE_FILE,
            DOCKERFILE,
            sb_codegen::pods::BUILD_SCRIPT,
            "traefik/traefik.yml",
            "traefik/dynamic/routers.yaml",
        ] {
            assert!(dir.join(path).exists(), "{path}");
            assert!(report.files.iter().any(|f| f == path), "{path}");
        }
        // Not the code: that is the other button.
        assert!(!dir.join("Cargo.toml").exists());

        let stamp = |path: &str| fs::metadata(dir.join(path)).unwrap().modified().unwrap();
        let before = stamp(BASE_COMPOSE_FILE);
        std::thread::sleep(Duration::from_millis(20));
        project.pods.service_memory = "200m".into();
        export_infra(&project, &dir, false).unwrap();
        assert_eq!(stamp(BASE_COMPOSE_FILE), before);
        assert!(
            fs::read_to_string(dir.join(COMPOSE_FILE))
                .unwrap()
                .contains("mem_limit: 200m")
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_secrets_of_garage_are_drawn_once() {
        use sb_codegen::pods::{GARAGE_INIT, GARAGE_RPC_ENV, GARAGE_S3_ENV};
        let dir = temp("garage");
        // Without an object step, nothing of Garage is written.
        export_infra(&sample::orders(), &dir, false).unwrap();
        assert!(!dir.join("garage").exists());

        let mut project = sample::orders();
        sample::add_jwt(&mut project);
        sample::add_avatars(&mut project);
        export_infra(&project, &dir, false).unwrap();
        assert!(dir.join(GARAGE_INIT).exists() && dir.join("garage/garage.toml").exists());
        let read = |path: &str| fs::read_to_string(dir.join(path)).unwrap();
        let rpc = read(GARAGE_RPC_ENV);
        let secret = rpc.trim().strip_prefix("GARAGE_RPC_SECRET=").unwrap();
        assert!(secret.len() == 64 && secret.bytes().all(|b| b.is_ascii_hexdigit()));
        let s3 = read(GARAGE_S3_ENV);
        let mut lines = s3.lines();
        let id = lines
            .next()
            .unwrap()
            .strip_prefix("AWS_ACCESS_KEY_ID=GK")
            .unwrap();
        let key = lines
            .next()
            .unwrap()
            .strip_prefix("AWS_SECRET_ACCESS_KEY=")
            .unwrap();
        assert_eq!((id.len(), key.len()), (24, 64));
        assert_ne!(secret, key);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join(GARAGE_S3_ENV))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "{mode:o}");
        }
        // The next export keeps them: the store knows this key.
        export_infra(&project, &dir, false).unwrap();
        assert_eq!((read(GARAGE_RPC_ENV), read(GARAGE_S3_ENV)), (rpc, s3));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_project_with_errors_exports_nothing() {
        let dir = temp("bad");
        let mut project = sample::orders();
        project.pods.service_memory = "lots".into();
        assert!(
            export_infra(&project, &dir, false)
                .unwrap_err()
                .contains("error(s)")
        );
        assert!(!dir.exists());
    }

    #[test]
    fn a_file_edited_by_hand_is_kept_and_the_new_one_put_next_to_it() {
        let dir = temp("edited");
        let mut project = sample::orders();
        export_infra(&project, &dir, false).unwrap();
        let path = dir.join(COMPOSE_FILE);
        let read = |p: &Path| fs::read_to_string(p).unwrap();
        let by_hand = format!("{}# cpuset by hand\n", read(&path));
        fs::write(&path, &by_hand).unwrap();
        // The project brings nothing new to the file: it is left alone, without a word.
        let report = export_infra(&project, &dir, false).unwrap();
        assert_eq!((read(&path), report.kept.len()), (by_hand.clone(), 0));

        project.pods.service_memory = "200m".into();
        let proposed = dir.join(format!("{COMPOSE_FILE}.sb-new"));
        for _ in 0..2 {
            let report = export_infra(&project, &dir, false).unwrap();
            assert_eq!(report.kept, vec![COMPOSE_FILE.to_string()]);
            assert_eq!(read(&path), by_hand);
            assert!(read(&proposed).contains("mem_limit: 200m"));
        }

        // Asked to overwrite: the edited file is saved aside first.
        let report = export_infra(&project, &dir, true).unwrap();
        assert!(report.kept.is_empty());
        assert!(read(&path).contains("mem_limit: 200m"));
        assert_eq!(read(&dir.join(format!("{COMPOSE_FILE}.sb-old"))), by_hand);
        assert!(!proposed.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_of_an_export_without_a_record_is_not_overwritten() {
        let dir = temp("unrecorded");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(COMPOSE_FILE), "services: {}\n").unwrap();
        let report = export_infra(&sample::orders(), &dir, false).unwrap();
        assert_eq!(report.kept, vec![COMPOSE_FILE.to_string()]);
        assert_eq!(
            fs::read_to_string(dir.join(COMPOSE_FILE)).unwrap(),
            "services: {}\n"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
