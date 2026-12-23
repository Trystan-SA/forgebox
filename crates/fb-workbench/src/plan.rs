use serde::Deserialize;

use crate::error::Error;

const COMMAND_MAX: usize = 1000;
const NPM: &[&str] = &["registry.npmjs.org"];
const GO: &[&str] = &["proxy.golang.org", "sum.golang.org"];
const MAVEN: &[&str] = &["repo.maven.apache.org"];
const CRATES: &[&str] = &["crates.io", "index.crates.io", "static.crates.io"];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub install: Option<String>,
    pub run: Option<String>,
    pub port: Option<u16>,
    pub domains: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Root {
    pub files: Vec<String>,
    pub package_json: Option<String>,
    pub forgebox_yml: Option<String>,
    pub apps: Vec<App>,
}

#[derive(Debug, Clone, Default)]
pub struct App {
    pub folder: String,
    pub files: Vec<String>,
    pub package_json: Option<String>,
}

pub const APP_FOLDERS: [&str; 2] = ["web", "frontend"];

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Overrides {
    install: Option<String>,
    run: Option<String>,
    port: Option<i64>,
}

impl Plan {
    pub fn of(root: &Root) -> Result<Plan, Error> {
        let mut detected = detect(root);
        for (file, domains) in [("go.mod", GO), ("pom.xml", MAVEN)] {
            if has(root, file) {
                detected
                    .domains
                    .extend(domains.iter().map(|d| (*d).to_string()));
            }
        }
        match root.forgebox_yml.as_deref() {
            Some(yml) => apply(detected, parse(yml)?),
            None => Ok(detected),
        }
    }

    pub fn preview_port(&self) -> Option<u16> {
        self.run.as_ref().and(self.port)
    }
}

fn has(root: &Root, name: &str) -> bool {
    root.files.iter().any(|file| file == name)
}

fn has_dev_script(package_json: Option<&str>) -> bool {
    package_json
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
        .is_some_and(|value| value["scripts"]["dev"].is_string())
}

fn plan(install: &str, run: Option<&str>, port: Option<u16>, domains: &[&str]) -> Plan {
    Plan {
        install: Some(install.to_string()),
        run: run.map(str::to_string),
        port,
        domains: domains.iter().map(|d| (*d).to_string()).collect(),
    }
}

fn detect_app(root: &Root) -> Option<Plan> {
    let app = root
        .apps
        .iter()
        .find(|app| has_dev_script(app.package_json.as_deref()))?;
    let found = detect(&Root {
        files: app
            .files
            .iter()
            .cloned()
            .chain(["package.json".to_string()])
            .collect(),
        package_json: app.package_json.clone(),
        ..Root::default()
    });
    let inside = |command: String| format!("cd {} && {command}", app.folder);
    let mut install = found.install.map(inside);
    let mut domains = Vec::new();
    if has(root, "Cargo.toml") {
        install = install.map(|command| format!("cargo fetch && {command}"));
        domains.extend(CRATES.iter().map(|d| (*d).to_string()));
    }
    domains.extend(found.domains);
    Some(Plan {
        install,
        run: found.run.map(inside),
        port: found.port,
        domains,
    })
}

fn detect(root: &Root) -> Plan {
    if !has(root, "package.json")
        && let Some(plan) = detect_app(root)
    {
        return plan;
    }
    if has(root, "package.json") {
        if !has_dev_script(root.package_json.as_deref()) {
            return plan("npm install", None, None, NPM);
        }
        return if has(root, "pnpm-lock.yaml") {
            plan(
                "pnpm install --frozen-lockfile",
                Some("pnpm run dev"),
                Some(3000),
                NPM,
            )
        } else if has(root, "package-lock.json") {
            plan("npm ci", Some("npm run dev"), Some(3000), NPM)
        } else {
            plan("npm install", Some("npm run dev"), Some(3000), NPM)
        };
    }
    if has(root, "Cargo.toml") {
        return plan("cargo fetch", None, None, CRATES);
    }
    Plan::default()
}

fn parse(yml: &str) -> Result<Overrides, Error> {
    if yml.trim().is_empty() {
        return Ok(Overrides::default());
    }
    serde_norway::from_str(yml).map_err(|err| Error::Plan(err.to_string()))
}

fn command(value: Option<String>, current: Option<String>) -> Result<Option<String>, Error> {
    match value {
        None => Ok(current),
        Some(text) if text.chars().count() > COMMAND_MAX => Err(Error::Plan(format!(
            "a command is longer than {COMMAND_MAX} characters"
        ))),
        Some(text) if text.trim().is_empty() => Ok(None),
        Some(text) => Ok(Some(text)),
    }
}

fn apply(mut plan: Plan, overrides: Overrides) -> Result<Plan, Error> {
    plan.install = command(overrides.install, plan.install)?;
    plan.run = command(overrides.run, plan.run)?;
    if let Some(port) = overrides.port {
        let port = u16::try_from(port)
            .ok()
            .filter(|port| *port > 0)
            .ok_or_else(|| Error::Plan("port must be between 1 and 65535".to_string()))?;
        plan.port = Some(port);
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    const DEV: &str = r#"{"scripts":{"dev":"vite"}}"#;
    const NO_DEV: &str = r#"{"scripts":{"build":"tsc"}}"#;

    fn root(files: &[&str], package_json: Option<&str>, yml: Option<&str>) -> Root {
        Root {
            files: files.iter().map(|f| (*f).to_string()).collect(),
            package_json: package_json.map(str::to_string),
            forgebox_yml: yml.map(str::to_string),
            ..Root::default()
        }
    }

    fn plan(install: Option<&str>, run: Option<&str>, port: Option<u16>, domains: &[&str]) -> Plan {
        Plan {
            install: install.map(str::to_string),
            run: run.map(str::to_string),
            port,
            domains: domains.iter().map(|d| (*d).to_string()).collect(),
        }
    }

    #[rstest]
    #[case(
        root(&["package.json", "pnpm-lock.yaml", "package-lock.json"], Some(DEV), None),
        plan(Some("pnpm install --frozen-lockfile"), Some("pnpm run dev"), Some(3000), &["registry.npmjs.org"])
    )]
    #[case(
        root(&["package.json", "package-lock.json"], Some(DEV), None),
        plan(Some("npm ci"), Some("npm run dev"), Some(3000), &["registry.npmjs.org"])
    )]
    #[case(
        root(&["package.json"], Some(DEV), None),
        plan(Some("npm install"), Some("npm run dev"), Some(3000), &["registry.npmjs.org"])
    )]
    #[case(
        root(&["package.json"], Some(NO_DEV), None),
        plan(Some("npm install"), None, None, &["registry.npmjs.org"])
    )]
    #[case(
        root(&["package.json", "package-lock.json"], Some("not json"), None),
        plan(Some("npm install"), None, None, &["registry.npmjs.org"])
    )]
    #[case(
        root(&["Cargo.toml", "src"], None, None),
        plan(Some("cargo fetch"), None, None, &["crates.io", "index.crates.io", "static.crates.io"])
    )]
    #[case(root(&["README.md"], None, None), plan(None, None, None, &[]))]
    #[case(root(&[], None, None), plan(None, None, None, &[]))]
    fn detection(#[case] root: Root, #[case] expected: Plan) {
        assert_eq!(Plan::of(&root), Ok(expected));
    }

    #[rstest]
    #[case(&["go.mod"], None, &["proxy.golang.org", "sum.golang.org"])]
    #[case(&["pom.xml"], None, &["repo.maven.apache.org"])]
    #[case(&["package.json", "go.mod"], Some("npm install"), &["registry.npmjs.org", "proxy.golang.org", "sum.golang.org"])]
    #[case(&["package.json", "pom.xml"], Some("npm install"), &["registry.npmjs.org", "repo.maven.apache.org"])]
    #[case(&["Cargo.toml", "pom.xml"], Some("cargo fetch"), &["crates.io", "index.crates.io", "static.crates.io", "repo.maven.apache.org"])]
    fn go_and_maven_add_their_registry_to_any_plan(
        #[case] files: &[&str],
        #[case] install: Option<&str>,
        #[case] domains: &[&str],
    ) {
        assert_eq!(
            Plan::of(&root(files, Some(NO_DEV), None)),
            Ok(plan(install, None, None, domains))
        );
    }

    #[test]
    fn package_json_wins_over_cargo_toml() {
        let got = Plan::of(&root(&["Cargo.toml", "package.json"], Some(NO_DEV), None)).unwrap();
        assert_eq!(got.install.as_deref(), Some("npm install"));
    }

    #[test]
    fn yml_overrides_only_the_keys_it_sets() {
        let yml = "run: pnpm dev --host 0.0.0.0\nport: 5173\n";
        let got = Plan::of(&root(&["package.json"], Some(NO_DEV), Some(yml))).unwrap();
        assert_eq!(
            got,
            plan(
                Some("npm install"),
                Some("pnpm dev --host 0.0.0.0"),
                Some(5173),
                &["registry.npmjs.org"]
            )
        );
    }

    #[test]
    fn yml_alone_defines_a_plan_with_no_domains() {
        let yml = "install: make deps\nrun: make serve\nport: 8080\n";
        let got = Plan::of(&root(&["Makefile"], None, Some(yml))).unwrap();
        assert_eq!(
            got,
            plan(Some("make deps"), Some("make serve"), Some(8080), &[])
        );
    }

    #[test]
    fn empty_string_switches_a_step_off() {
        let got = Plan::of(&root(
            &["package.json"],
            Some(DEV),
            Some("install: ''\nrun: ''\n"),
        ))
        .unwrap();
        assert_eq!(got.install, None);
        assert_eq!(got.run, None);
    }

    #[test]
    fn empty_yml_changes_nothing() {
        let with = Plan::of(&root(&["package.json"], Some(DEV), Some(""))).unwrap();
        let without = Plan::of(&root(&["package.json"], Some(DEV), None)).unwrap();
        assert_eq!(with, without);
    }

    #[rstest]
    #[case("install: [")]
    #[case("domains: [evil.example]")]
    #[case("unknown: 1")]
    #[case("port: 0")]
    #[case("port: 65536")]
    #[case("port: -1")]
    #[case("port: abc")]
    fn invalid_yml_is_refused(#[case] yml: &str) {
        let err = Plan::of(&root(&["package.json"], Some(DEV), Some(yml))).unwrap_err();
        assert!(matches!(err, Error::Plan(_)), "{err:?}");
    }

    #[test]
    fn a_command_over_1000_characters_is_refused() {
        let ok = format!("run: {}\n", "a".repeat(1000));
        let long = format!("run: {}\n", "a".repeat(1001));
        assert!(Plan::of(&root(&[], None, Some(&ok))).is_ok());
        assert!(matches!(
            Plan::of(&root(&[], None, Some(&long))),
            Err(Error::Plan(_))
        ));
    }

    #[rstest]
    #[case(plan(None, Some("x"), Some(3000), &[]), Some(3000))]
    #[case(plan(None, Some("x"), None, &[]), None)]
    #[case(plan(None, None, Some(3000), &[]), None)]
    fn preview_needs_a_run_command_and_a_port(#[case] plan: Plan, #[case] expected: Option<u16>) {
        assert_eq!(plan.preview_port(), expected);
    }

    const DEV_SCRIPT: &str = r#"{"scripts":{"dev":"vite"}}"#;

    fn with_app(files: &[&str], folder: &str, app_files: &[&str], package_json: &str) -> Root {
        Root {
            files: files.iter().map(|f| (*f).to_string()).collect(),
            apps: vec![App {
                folder: folder.into(),
                files: app_files.iter().map(|f| (*f).to_string()).collect(),
                package_json: Some(package_json.into()),
            }],
            ..Root::default()
        }
    }

    #[rstest]
    #[case::rust_and_web(
        &["Cargo.toml"], "web", &["package-lock.json"],
        "cargo fetch && cd web && npm ci", "cd web && npm run dev",
        &["crates.io", "index.crates.io", "static.crates.io", "registry.npmjs.org"]
    )]
    #[case::pnpm_alone(
        &[], "frontend", &["pnpm-lock.yaml"],
        "cd frontend && pnpm install --frozen-lockfile", "cd frontend && pnpm run dev",
        &["registry.npmjs.org"]
    )]
    fn an_app_in_a_folder_is_run_when_the_root_has_none(
        #[case] files: &[&str],
        #[case] folder: &str,
        #[case] app_files: &[&str],
        #[case] install: &str,
        #[case] run: &str,
        #[case] domains: &[&str],
    ) {
        let found = Plan::of(&with_app(files, folder, app_files, DEV_SCRIPT)).unwrap();
        assert_eq!(
            found,
            self::plan(Some(install), Some(run), Some(3000), domains)
        );
    }

    #[rstest]
    #[case::no_dev_script(&["Cargo.toml"], "{}")]
    #[case::a_root_package(&["package.json"], DEV_SCRIPT)]
    fn a_folder_is_not_looked_at(#[case] files: &[&str], #[case] package_json: &str) {
        let found = Plan::of(&with_app(files, "web", &[], package_json)).unwrap();
        assert!(!found.run.unwrap_or_default().contains("cd web"));
    }
}
