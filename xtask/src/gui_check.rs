//! `cargo xtask gui-check`: the GPU frontend on a virtual display, in a
//! container, driven by a scenario.
//!
//! `deco` with the `gui` feature and `xtask` (whose `gui-check-drive`
//! subcommand runs inside) are built in [`BUILDER`], a Rust image on the same
//! Debian release as the image in `xtask/gui-check/`, so the binaries need no
//! newer glibc than that image has, whatever the host's. The host only
//! downloads the crates, and the build has no network. Then one container
//! runs each scenario. Only build output goes in: the two binaries and the
//! scenario directory, all mounted read-only. The container has no network,
//! no capabilities and a read-only root filesystem, and runs as an
//! unprivileged user. What it observes is
//! written to `target/gui-check/<scenario>/`; `drive.rs` lists the files.
//!
//! Scenarios live in `xtask/gui-check/scenarios/`; `scenario.rs` describes
//! their format. docs/testing.md describes how to read the output and how to
//! move the image's pinned Debian snapshot.

mod drive;
mod image;
mod scenario;

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};

pub use drive::run as drive;

/// The image's name. The tag is a hash of the files the image is built from,
/// so a changed Dockerfile builds a new image and an unchanged one is reused.
const IMAGE: &str = "deco-gui-check";
/// The image `deco` and `xtask` are built in. Its Debian release is the
/// image's, so the binaries link against the same glibc; one built on a newer
/// host does not start in the image. The digest pins the content.
const BUILDER: &str =
    "rust:1.100.1-slim-trixie@sha256:391b75c3f92c9be38199a8c5b93a4e05394f1b33e288aac99f327706f918a578";
/// The toolchain in [`BUILDER`]. Naming it keeps `rust-toolchain.toml`'s
/// `stable` from sending rustup to the network.
const BUILDER_TOOLCHAIN: &str = "1.100.1";
/// The id the container runs as when the host user is root, so that nothing
/// in it runs as root.
#[cfg(unix)]
const UNPRIVILEGED: &str = "10001:10001";

/// Variables passed from the host to the container, and from there to the
/// editor: wgpu's backend and adapter choice, and the log filter.
/// `WGPU_BACKEND=gl` runs the same scenario on Mesa's OpenGL driver instead of
/// its Vulkan one.
const PASSED_THROUGH: &[&str] = &[
    "WGPU_BACKEND",
    "WGPU_ADAPTER_NAME",
    "RUST_LOG",
    "RUST_BACKTRACE",
];

/// The [`PASSED_THROUGH`] variables that are set, with their values.
fn passed_through() -> Vec<(String, String)> {
    PASSED_THROUGH
        .iter()
        .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)))
        .collect()
}

/// What `cargo xtask gui-check` was asked to do.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The scenarios to run, by directory name. Empty means all.
    pub scenarios: Vec<String>,
    /// An already-built `deco` to run instead of building one.
    pub deco: Option<PathBuf>,
    /// Where the base image is pulled from: Docker Hub's `library` namespace,
    /// or a mirror of it.
    pub registry: String,
    /// The network `docker build` uses, when the default bridge cannot reach
    /// the Debian snapshot.
    pub build_network: Option<String>,
}

/// Runs the scenarios and reports where their output is. Fails if any
/// scenario failed.
pub fn run(root: &Path, options: &Options) -> Result<()> {
    let image_dir = root.join("xtask/gui-check");
    let scenarios = scenarios(&image_dir.join("scenarios"), &options.scenarios)?;

    let built = build_binaries(root, options)?;
    let deco = options.deco.clone().unwrap_or(built.deco);
    let deco = deco
        .canonicalize()
        .with_context(|| format!("{} does not exist", deco.display()))?;
    let xtask = built.xtask;

    let image = build_image(&image_dir, options)?;
    let mut failed = Vec::new();
    for (name, dir) in &scenarios {
        let out = root.join("target/gui-check").join(name);
        eprintln!("gui-check: {name}");
        match run_one(&image, dir, &out, &deco, &xtask) {
            Ok(()) => eprintln!("gui-check: {name} passed; output in {}", out.display()),
            Err(error) => {
                eprintln!(
                    "gui-check: {name} failed: {error:#}; output in {}",
                    out.display()
                );
                failed.push(name.clone());
            }
        }
    }
    if !failed.is_empty() {
        bail!(
            "{} of {} scenarios failed: {}",
            failed.len(),
            scenarios.len(),
            failed.join(", ")
        );
    }
    Ok(())
}

/// The binaries mounted into the container.
struct Built {
    deco: PathBuf,
    xtask: PathBuf,
}

/// Builds `deco` (unless `--deco` names one) and `xtask` in [`BUILDER`].
///
/// The crates are downloaded on the host into a cargo home under
/// `target/gui-check-build/`, and the build runs offline with no network, so
/// the container only reads the source tree and writes its own directory.
fn build_binaries(root: &Path, options: &Options) -> Result<Built> {
    let dir = root.join("target/gui-check-build");
    let cargo_home = dir.join("cargo");
    std::fs::create_dir_all(&cargo_home)
        .with_context(|| format!("creating {}", cargo_home.display()))?;
    let cargo_home_text = cargo_home.to_string_lossy().into_owned();
    crate::run_with_env(
        root,
        "cargo",
        &["fetch", "--locked"],
        &[("CARGO_HOME", &cargo_home_text)],
    )?;

    let mut packages = vec!["-p", "xtask"];
    if options.deco.is_none() {
        packages.extend(["-p", "deco", "--features", "deco/gui"]);
    }
    // The build writes files the host keeps, so it runs as their owner,
    // root included, rather than as the scenario's unprivileged user.
    let user = owner_of(&dir)?;
    let builder = format!("{}/{BUILDER}", options.registry);
    let mut args = vec![
        "run".to_string(),
        "--rm".into(),
        "--network=none".into(),
        "--cap-drop=ALL".into(),
        "--security-opt=no-new-privileges".into(),
        format!("--user={user}"),
        "--mount".into(),
        format!("type=bind,source={},target=/src,readonly", root.display()),
        "--mount".into(),
        format!("type=bind,source={},target=/build", dir.display()),
        "--workdir=/src".into(),
        "--env=HOME=/build".into(),
        "--env=CARGO_HOME=/build/cargo".into(),
        "--env=CARGO_TARGET_DIR=/build/target".into(),
        format!("--env=RUSTUP_TOOLCHAIN={BUILDER_TOOLCHAIN}"),
        builder,
        "cargo".into(),
        "build".into(),
        "--offline".into(),
        "--locked".into(),
        "--release".into(),
    ];
    args.extend(packages.iter().map(|arg| arg.to_string()));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    crate::run_with_env(root, "docker", &args, &[])?;

    let release = dir.join("target/release");
    Ok(Built {
        deco: release.join("deco"),
        xtask: release.join("xtask"),
    })
}

/// The scenario directories under `dir`, by name: those `wanted`, or all of
/// them in name order.
fn scenarios(dir: &Path, wanted: &[String]) -> Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        if entry.path().join("scenario").is_file() {
            found.push((
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            ));
        }
    }
    found.sort();
    if wanted.is_empty() {
        return Ok(found);
    }
    wanted
        .iter()
        .map(|name| {
            found
                .iter()
                .find(|(known, _)| known == name)
                .cloned()
                .with_context(|| format!("there is no scenario `{name}` in {}", dir.display()))
        })
        .collect()
}

/// The image's tag: a hash of every file in the image's build context.
fn image_tag(dir: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    for name in ["Dockerfile", "snapshot.sources"] {
        let bytes = std::fs::read(dir.join(name)).with_context(|| format!("reading {name}"))?;
        hash.update(name.as_bytes());
        hash.update((bytes.len() as u64).to_be_bytes());
        hash.update(&bytes);
    }
    let digest = hash.finalize();
    Ok(digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Builds the image unless one with the same tag exists, and returns its
/// name.
fn build_image(dir: &Path, options: &Options) -> Result<String> {
    let image = format!("{IMAGE}:{}", image_tag(dir)?);
    let present = Command::new("docker")
        .args(["image", "inspect", "--format", "{{.Id}}", &image])
        .output()
        .context("could not run `docker`; gui-check needs Docker")?
        .status
        .success();
    if present {
        eprintln!("gui-check: using the image {image}");
        return Ok(image);
    }
    let registry = format!("REGISTRY={}", options.registry);
    let mut args = vec!["build", "--build-arg", &registry, "--tag", &image];
    if let Some(network) = &options.build_network {
        args.extend(["--network", network]);
    }
    args.push(".");
    crate::run_with_env(dir, "docker", &args, &[])?;
    Ok(image)
}

/// Runs one scenario in a fresh container.
fn run_one(image: &str, scenario: &Path, out: &Path, deco: &Path, xtask: &Path) -> Result<()> {
    if out.exists() {
        std::fs::remove_dir_all(out).with_context(|| format!("removing {}", out.display()))?;
    }
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let user = container_user(out)?;

    let mount = |from: &Path, to: &str, read_only: bool| {
        format!(
            "type=bind,source={},target={to}{}",
            from.display(),
            if read_only { ",readonly" } else { "" }
        )
    };
    let mut args = vec![
        "run".to_string(),
        "--rm".into(),
        "--network=none".into(),
        "--read-only".into(),
        "--tmpfs=/tmp:rw,size=512m".into(),
        "--cap-drop=ALL".into(),
        "--security-opt=no-new-privileges".into(),
        format!("--user={user}"),
        "--mount".into(),
        mount(deco, "/opt/deco/deco", true),
        "--mount".into(),
        mount(xtask, "/opt/deco/xtask", true),
        "--mount".into(),
        mount(scenario, "/scenario", true),
        "--mount".into(),
        mount(out, "/out", false),
    ];
    for (name, value) in passed_through() {
        args.push(format!("--env={name}={value}"));
    }
    args.extend([
        image.into(),
        "/opt/deco/xtask".into(),
        "gui-check-drive".into(),
        "--scenario=/scenario".into(),
        "--out=/out".into(),
        "--deco=/opt/deco/deco".into(),
    ]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    crate::run_with_env(out, "docker", &args, &[])
}

/// The user the container runs as: the owner of `out`, so the host user can
/// read and remove what the container writes, or an unprivileged id when
/// that owner is root. In the second case `out` is opened to that id.
#[cfg(unix)]
fn container_user(out: &Path) -> Result<String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let metadata = std::fs::metadata(out)?;
    if metadata.uid() == 0 {
        std::fs::set_permissions(out, std::fs::Permissions::from_mode(0o777))?;
        Ok(UNPRIVILEGED.to_string())
    } else {
        Ok(format!("{}:{}", metadata.uid(), metadata.gid()))
    }
}

/// `uid:gid` of whoever owns `path`.
#[cfg(unix)]
fn owner_of(path: &Path) -> Result<String> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path)?;
    Ok(format!("{}:{}", metadata.uid(), metadata.gid()))
}

#[cfg(not(unix))]
fn owner_of(_path: &Path) -> Result<String> {
    bail!("`cargo xtask gui-check` runs on a Linux host")
}

/// Elsewhere the host cannot build the Linux binaries that the container
/// runs, so the check stops here.
#[cfg(not(unix))]
fn container_user(_out: &Path) -> Result<String> {
    bail!("`cargo xtask gui-check` runs on a Linux host")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_committed_scenario_parses() {
        let dir = crate::repository_root()
            .unwrap()
            .join("xtask/gui-check/scenarios");
        let found = scenarios(&dir, &[]).unwrap();
        assert!(!found.is_empty());
        for (name, path) in found {
            let text = std::fs::read_to_string(path.join("scenario")).unwrap();
            scenario::parse(&text).unwrap_or_else(|error| panic!("{name}: {error:#}"));
        }
    }

    #[test]
    fn an_unknown_scenario_is_named_in_the_error() {
        let dir = crate::repository_root()
            .unwrap()
            .join("xtask/gui-check/scenarios");
        let error = scenarios(&dir, &["no-such-scenario".into()]).unwrap_err();
        assert!(error.to_string().contains("no-such-scenario"));
    }

    #[test]
    fn the_image_tag_follows_the_build_context() {
        let dir = crate::repository_root().unwrap().join("xtask/gui-check");
        let tag = image_tag(&dir).unwrap();
        assert_eq!(tag.len(), 12);
        assert_eq!(tag, image_tag(&dir).unwrap());
    }
}
