//! An official macOS release is Developer ID signed, notarized, stapled and
//! Gatekeeper-checked, or it does not exist (WB-pkg-1, WB-pkg-7). The Apple
//! tools run only on a Mac, so these tests put fakes of them (`codesign`,
//! `xcrun`, `spctl`, `hdiutil`, ...) first on PATH in a copy of the packaging
//! scripts and drive the real scripts through the credential matrix and the
//! verification flow. The fakes keep their state inside the artefact (a
//! signature records a digest of what it covers), so tampering after signing
//! is caught the way the real tools catch it.
//!
//! ```text
//! GOAL: a macOS release build with any credential missing, any step skipped,
//!       or any artefact altered after signing fails before it can be
//!       attached to a release; local and CI builds stay ad hoc.
//! SOURCE: WB-pkg-1 (installs like a normal program), WB-pkg-7 (a release is
//!         a draft of verified packages); Apple's Developer ID, notarization
//!         and Gatekeeper documentation.
//! INVARIANTS:
//!   1. WB_RELEASE=1 needs all six credentials; each missing one is named,
//!      none is ever printed.
//!   2. The identity is a Developer ID Application one for the notary's team.
//!   3. A release never takes a test shortcut (stand-in program, no icon,
//!      bundle only).
//!   4. App and .dmg are signed, notarized (Accepted), stapled, and the
//!      final .dmg is verified as mounted: signature, team, hardened
//!      runtime, ticket, Gatekeeper.
//!   5. Without WB_RELEASE the ad hoc build still works.
//! SCENARIOS: the tests below.
//! ```

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TEAM: &str = "ABCDE12345";
const IDENTITY: &str = "Developer ID Application: Example (ABCDE12345)";
const PASSWORD: &str = "sentinel-notary-password-xyzzy";
const CERT: &str = "sentinel-p12-base64-plugh";
const CERT_PASSWORD: &str = "sentinel-p12-password-quux";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// One fake tool for every Apple command. It logs each call to $FAKE_LOG and
/// keeps its state in the files it signs. $FAKE_* switches break one step.
const FAKE: &str = r#"#!/bin/bash
tool=$(basename "$0")
echo "$tool $*" >> "$FAKE_LOG"
sum() { if [ -d "$1" ]; then (cd "$1" && find . -type f ! -path './Contents/_sig*' ! -path './Contents/_ticket' | sort | xargs cat | cksum); else cksum < "$1"; fi; }
sigfile() { if [ -d "$1" ]; then echo "$1/Contents/_sig"; else echo "$1.sig"; fi; }
ticket() { if [ -d "$1" ]; then echo "$1/Contents/_ticket"; else echo "$1.ticket"; fi; }
last() { printf '%s\n' "${!#}"; }
case "$tool" in
  lipo)
    if [ "$1" = -create ]; then cat "${@:4}" > "$3"; else echo "x86_64 arm64"; fi ;;
  sips) for a; do out=$a; done; : > "$out" ;;
  iconutil) : > "$4" ;;
  ditto) src=${@: -2:1}; tar -C "$(dirname "$src")" -cf "$(last "$@")" "$(basename "$src")" ;;
  codesign)
    case "$1" in
      --verify)
        target=$(last "$@"); f=$(sigfile "$target")
        [ -f "$f" ] || { echo "$target: code object is not signed at all" >&2; exit 1; }
        [ "$(sed -n 3p "$f")" = "$(sum "$target")" ] || { echo "$target: a sealed resource is missing or invalid" >&2; exit 1; } ;;
      -dv) target=$(last "$@"); f=$(sigfile "$target")
        [ -f "$f" ] || { echo "$target: code object is not signed at all" >&2; exit 1; }
        { echo "Identifier=ai.wanderbooks.app"
          if [ "$(sed -n 1p "$f")" = - ]; then echo "Signature=adhoc"; else echo "Authority=$(sed -n 1p "$f")"; echo "TeamIdentifier=$(sed -n 4p "$f")"; fi
          [ "$(sed -n 2p "$f")" = runtime ] && echo "CodeDirectory v=20500 flags=0x10000(runtime)"; } >&2 ;;
      *) runtime=no; id=; target=$(last "$@")
         prev=; for a in "$@"; do [ "$prev" = --sign ] && id=$a; [ "$prev" = --options ] && runtime=$a; prev=$a; done
         team=$(printf '%s' "$id" | sed -n 's/.*(\(.*\))$/\1/p')
         [ -n "$FAKE_SIGN_AS" ] && { id=$FAKE_SIGN_AS; team=${FAKE_SIGN_TEAM:-$team}; }
         printf '%s\n%s\n%s\n%s\n' "$id" "$runtime" "$(sum "$target")" "$team" > "$(sigfile "$target")"
         ;;
    esac ;;
  xcrun)
    sub=$1; shift
    case "$sub" in
      notarytool) shift  # submit
        target=$1
        echo "Untrusted diagnostic containing $WB_NOTARY_PASSWORD" >&2
        echo "Conducting pre-submission checks for $(basename "$target")"
        [ -n "$FAKE_TAMPER_AFTER_NOTARY" ] && [ "${target##*.}" = dmg ] && echo tampered >> "$target"
        if [ -n "$FAKE_NOTARY_STATUS" ]; then echo "  status: $FAKE_NOTARY_STATUS"; else echo "  status: Accepted"; fi
        [ -n "$FAKE_NOTARY_EXIT" ] && exit "$FAKE_NOTARY_EXIT"; exit 0 ;;
      stapler)
        case "$1" in
          staple) [ -n "$FAKE_NO_STAPLE" ] || echo ticket > "$(ticket "$2")" ;;
          validate) [ -f "$(ticket "$2")" ] || { echo "The validate action failed!" >&2; exit 65; } ;;
        esac ;;
    esac ;;
  spctl)
    [ -n "$FAKE_SPCTL_REJECT" ] && { echo "rejected" >&2; exit 3; }
    target=$(last "$@"); [ -f "$(sigfile "$target")" ] || { echo "rejected (no usable signature)" >&2; exit 3; }
    [ "$(sed -n 1p "$(sigfile "$target")")" = - ] && { echo "rejected (adhoc)" >&2; exit 3; }; exit 0 ;;
  hdiutil)
    case "$1" in
      create) src=; prev=; for a in "$@"; do [ "$prev" = -srcfolder ] && src=$a; prev=$a; done; out=$(last "$@")
        [ -n "$FAKE_TAMPER_APP_IN_DMG" ] && echo evil >> "$src/Wanderbooks.app/Contents/MacOS/wanderbooks"
        tar -C "$src" -cf "$out" . ;;
      attach) mnt=; prev=; for a in "$@"; do [ "$prev" = -mountpoint ] && mnt=$a; prev=$a; done
        tar -C "$mnt" -xf "$2" ;;
      detach) : ;;
    esac ;;
  security|uuidgen) echo fake-security-output ;;
esac
exit 0
"#;

struct Sandbox {
    dir: tempfile::TempDir,
    bin: PathBuf,
}

impl Sandbox {
    /// A copy of the packaging scripts with the Apple tools faked.
    fn new() -> Sandbox {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("repo");
        let macos = root.join("deploy/packaging/macos");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::create_dir_all(root.join("deploy/packaging/icons")).unwrap();
        std::fs::create_dir_all(root.join("crates/ledger-cli")).unwrap();
        for f in std::fs::read_dir(repo().join("deploy/packaging/macos")).unwrap() {
            let f = f.unwrap().path();
            std::fs::copy(&f, macos.join(f.file_name().unwrap())).unwrap();
        }
        std::fs::copy(
            repo().join("deploy/packaging/version.sh"),
            root.join("deploy/packaging/version.sh"),
        )
        .unwrap();
        std::fs::write(
            root.join("crates/ledger-cli/Cargo.toml"),
            "version = \"0.0.7\"\n",
        )
        .unwrap();
        for f in [
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "THIRD-PARTY-NOTICES.txt",
            "deploy/packaging/icons/512x512.png",
        ] {
            std::fs::write(root.join(f), f).unwrap();
        }
        for t in ["aarch64-apple-darwin", "x86_64-apple-darwin"] {
            let d = root.join(format!("target/{t}/release"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("wanderbooks"), t).unwrap();
        }
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("fake"), FAKE).unwrap();
        for tool in [
            "lipo", "sips", "iconutil", "ditto", "codesign", "xcrun", "spctl", "hdiutil",
            "security", "uuidgen",
        ] {
            std::fs::write(bin.join(tool), FAKE).unwrap();
            std::fs::set_permissions(bin.join(tool), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        std::fs::remove_file(bin.join("fake")).unwrap();
        Sandbox { dir, bin }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("fake.log")).unwrap_or_default()
    }

    fn run(&self, script: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new("bash");
        cmd.arg(self.root().join("deploy/packaging/macos").join(script))
            .args(args)
            .current_dir(self.root())
            .env_clear()
            .env("HOME", self.dir.path())
            .env("TMPDIR", self.dir.path())
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("FAKE_LOG", self.dir.path().join("fake.log"));
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    fn build(&self, env: &[(&str, &str)]) -> Output {
        self.run("build-macos.sh", &["0.0.7"], env)
    }

    fn dmg(&self) -> PathBuf {
        self.root()
            .join("target/packages/0.0.7/Wanderbooks-0.0.7-macos-universal.dmg")
    }
}

/// The complete release environment.
fn release<'a>() -> Vec<(&'a str, &'a str)> {
    vec![
        ("WB_RELEASE", "1"),
        ("APPLE_CERTIFICATE_P12_BASE64", CERT),
        ("APPLE_CERTIFICATE_PASSWORD", CERT_PASSWORD),
        ("WB_SIGN_IDENTITY", IDENTITY),
        ("WB_NOTARY_APPLE_ID", "owner@example.com"),
        ("WB_NOTARY_TEAM_ID", TEAM),
        ("WB_NOTARY_PASSWORD", PASSWORD),
    ]
}

fn with<'a>(mut env: Vec<(&'a str, &'a str)>, k: &'a str, v: &'a str) -> Vec<(&'a str, &'a str)> {
    env.retain(|(key, _)| *key != k);
    env.push((k, v));
    env
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn assert_refused(o: &Output, why: &str) {
    let t = text(o);
    assert!(!o.status.success(), "should have failed ({why}): {t}");
    for secret in [PASSWORD, CERT, CERT_PASSWORD] {
        assert!(!t.contains(secret), "a secret was printed: {t}");
    }
}

// ---- the credential matrix --------------------------------------------------------

#[test]
fn a_release_names_each_missing_credential_and_prints_none() {
    for missing in [
        "APPLE_CERTIFICATE_P12_BASE64",
        "APPLE_CERTIFICATE_PASSWORD",
        "WB_SIGN_IDENTITY",
        "WB_NOTARY_APPLE_ID",
        "WB_NOTARY_TEAM_ID",
        "WB_NOTARY_PASSWORD",
    ] {
        let sb = Sandbox::new();
        let env = with(release(), missing, "");
        let o = sb.build(&env);
        assert_refused(&o, missing);
        assert!(
            text(&o).contains(missing),
            "{missing} is not named: {}",
            text(&o)
        );
        assert!(!sb.dmg().exists());
        assert!(
            sb.log().is_empty(),
            "{missing}: a tool ran before the credentials were checked: {}",
            sb.log()
        );
    }
}

#[test]
fn a_release_refuses_an_ad_hoc_or_foreign_identity_or_a_team_that_differs() {
    for (identity, team) in [
        ("-", TEAM),
        ("Apple Development: Example (ABCDE12345)", TEAM),
        (IDENTITY, "ZZZZZ99999"),
        (IDENTITY, "not-a-team"),
    ] {
        let sb = Sandbox::new();
        let env = with(
            with(release(), "WB_SIGN_IDENTITY", identity),
            "WB_NOTARY_TEAM_ID",
            team,
        );
        assert_refused(&sb.build(&env), identity);
        assert!(sb.log().is_empty());
    }
}

#[test]
fn a_release_takes_no_test_shortcut() {
    for (k, v) in [
        ("WB_NO_ICNS", "1"),
        ("WB_BUNDLE_ONLY", "1"),
        ("WB_PROGRAM", "/bin/true"),
    ] {
        let sb = Sandbox::new();
        assert_refused(&sb.build(&with(release(), k, v)), k);
        assert!(!sb.dmg().exists());
    }
}

#[test]
fn the_credential_check_runs_alone_before_any_build() {
    let sb = Sandbox::new();
    let o = sb.run(
        "check-release-credentials.sh",
        &[],
        &with(release(), "WB_NOTARY_PASSWORD", ""),
    );
    assert_refused(&o, "preflight");
    let ok = sb.run("check-release-credentials.sh", &[], &release());
    assert!(ok.status.success(), "{}", text(&ok));
}

// ---- the verification flow --------------------------------------------------------

#[test]
fn a_complete_release_signs_notarizes_staples_and_verifies_in_order() {
    let sb = Sandbox::new();
    let o = sb.build(&release());
    assert!(o.status.success(), "{}{}", text(&o), sb.log());
    assert!(sb.dmg().is_file());
    let t = text(&o);
    for secret in [PASSWORD, CERT, CERT_PASSWORD] {
        assert!(!t.contains(secret), "a secret was printed");
    }
    let log = sb.log();
    let at = |needle: &str, from: usize| {
        log[from..]
            .find(needle)
            .map(|i| i + from)
            .unwrap_or_else(|| panic!("`{needle}` not after {from} in:\n{log}"))
    };
    let sign_app = at("codesign --force --options runtime", 0);
    let notary_app = at("notarytool submit", sign_app);
    let staple_app = at("stapler staple", notary_app);
    let image = at("hdiutil create", staple_app);
    let sign_dmg = at("codesign --force --timestamp", image);
    let notary_dmg = at("notarytool submit", sign_dmg);
    let staple_dmg = at("stapler staple", notary_dmg);
    let mount = at("hdiutil attach", staple_dmg);
    let ticket = at("stapler validate", mount);
    at("spctl --assess --type execute", ticket);
}

#[test]
fn an_ad_hoc_build_without_a_release_still_works_and_says_it_is_not_notarized() {
    let sb = Sandbox::new();
    let o = sb.build(&[]);
    assert!(o.status.success(), "{}", text(&o));
    assert!(text(&o).contains("macOS signing skipped"));
    assert!(text(&o).contains("macOS notarization skipped"));
    assert!(!sb.log().contains("notarytool"));
}

#[test]
fn a_rejected_or_failed_notarization_stops_the_release() {
    for (status, exit) in [("Invalid", ""), ("Rejected", ""), ("", "1")] {
        let sb = Sandbox::new();
        let mut env = with(release(), "FAKE_NOTARY_STATUS", status);
        if !exit.is_empty() {
            env = with(env, "FAKE_NOTARY_EXIT", exit);
        }
        assert_refused(&sb.build(&env), status);
        assert!(
            !sb.dmg().exists(),
            "an unnotarized .dmg was left in the output"
        );
    }
}

#[test]
fn a_skipped_staple_stops_the_release() {
    let sb = Sandbox::new();
    assert_refused(
        &sb.build(&with(release(), "FAKE_NO_STAPLE", "1")),
        "no staple",
    );
    assert!(!sb.dmg().exists());
}

#[test]
fn gatekeeper_rejection_stops_the_release() {
    let sb = Sandbox::new();
    assert_refused(
        &sb.build(&with(release(), "FAKE_SPCTL_REJECT", "1")),
        "spctl",
    );
    assert!(!sb.dmg().exists());
}

#[test]
fn an_app_altered_inside_the_final_image_is_caught() {
    let sb = Sandbox::new();
    assert_refused(
        &sb.build(&with(release(), "FAKE_TAMPER_APP_IN_DMG", "1")),
        "tampered app",
    );
    assert!(!sb.dmg().exists());
}

#[test]
fn an_image_altered_after_signing_is_caught() {
    let sb = Sandbox::new();
    assert_refused(
        &sb.build(&with(release(), "FAKE_TAMPER_AFTER_NOTARY", "1")),
        "tampered dmg",
    );
    assert!(!sb.dmg().exists());
}

#[test]
fn a_signature_that_is_not_developer_id_for_the_team_is_caught() {
    for (id, team) in [
        ("-", ""),
        ("Developer ID Application: Other (ZZZZZ99999)", "ZZZZZ99999"),
    ] {
        let sb = Sandbox::new();
        let env = with(with(release(), "FAKE_SIGN_AS", id), "FAKE_SIGN_TEAM", team);
        assert_refused(&sb.build(&env), id);
        assert!(!sb.dmg().exists());
    }
}

#[test]
fn the_verifier_checks_a_finished_image_on_its_own_and_refuses_a_missing_one() {
    let sb = Sandbox::new();
    assert!(sb.build(&release()).status.success());
    let ok = sb.run(
        "verify-macos-dmg.sh",
        &[sb.dmg().to_str().unwrap()],
        &release(),
    );
    assert!(ok.status.success(), "{}", text(&ok));
    let gone = sb.run("verify-macos-dmg.sh", &["/nonexistent.dmg"], &release());
    assert_refused(&gone, "missing dmg");
    let no_team = sb.run(
        "verify-macos-dmg.sh",
        &[sb.dmg().to_str().unwrap()],
        &with(release(), "WB_NOTARY_TEAM_ID", ""),
    );
    assert_refused(&no_team, "no team");
}

// ---- the files the release runs ---------------------------------------------------

fn code_lines(path: &str) -> Vec<String> {
    let t = std::fs::read_to_string(repo().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    t.lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

#[test]
fn no_verification_step_can_be_turned_off_or_ignored() {
    for f in [
        "deploy/packaging/macos/build-macos.sh",
        "deploy/packaging/macos/verify-macos-dmg.sh",
        "deploy/packaging/macos/check-release-credentials.sh",
    ] {
        let lines = code_lines(f);
        assert!(lines.iter().any(|l| l == "set -euo pipefail"), "{f}");
        for l in &lines {
            for ok_to_ignore in ["|| true", "|| :", "set +e"] {
                assert!(
                    !l.contains(ok_to_ignore) || l.contains("detach") || l.contains("rm -"),
                    "{f}: {l}"
                );
            }
            assert!(
                !l.starts_with("set -x") && !l.contains("bash -x"),
                "{f}: would log secrets: {l}"
            );
        }
    }
}

#[test]
fn the_release_workflow_requires_the_credentials_before_it_builds_and_checks_the_uploaded_image() {
    let lines = code_lines(".github/workflows/release.yml");
    let pos = |needle: &str| {
        lines
            .iter()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle}"))
    };
    assert!(
        lines.iter().any(|l| l.contains("WB_RELEASE")),
        "the macos job never sets WB_RELEASE"
    );
    let preflight = pos("check-release-credentials.sh");
    let tests = lines
        .iter()
        .enumerate()
        .skip(pos("macOS (universal"))
        .find(|(_, l)| l.contains("cargo test --workspace"))
        .unwrap()
        .0;
    assert!(
        preflight < tests,
        "the credentials are checked only after the hours of tests"
    );
    assert!(preflight < pos("import-certificate.sh"));
    let build = pos("build-macos.sh ${{");
    let verify = pos("verify-macos-dmg.sh");
    let upload = lines
        .iter()
        .position(|l| l.contains("name: macos-dmg"))
        .unwrap();
    assert!(
        build < verify && verify < upload,
        "the image is uploaded unverified"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("codesign -dv") && l.contains("|| true")),
        "the signature check ignores failure"
    );
    assert!(
        lines.iter().any(|l| l.contains("allow_unsigned_macos")),
        "the by-hand ad hoc opt-in is gone or implicit"
    );
    // The certificate's keychain goes with the job, whatever happened.
    assert!(
        lines.iter().any(|l| l.starts_with("if: always()")),
        "the keychain is never deleted"
    );
}

#[test]
fn the_certificate_import_cleans_up_after_itself_and_prints_no_secret() {
    let lines = code_lines("deploy/packaging/macos/import-certificate.sh");
    assert!(
        lines.iter().any(|l| l.starts_with("trap ")),
        "no trap removes the .p12 on failure"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("umask 077")),
        "the .p12 is readable by others"
    );
    assert!(lines.iter().any(|l| l.contains("RUNNER_TEMP")));
    let cleanup = code_lines("deploy/packaging/macos/remove-keychain.sh");
    assert!(
        cleanup
            .iter()
            .any(|l| l.contains("security delete-keychain"))
    );
}

#[test]
fn signing_secrets_never_reach_the_test_or_compiler_processes() {
    let workflow = std::fs::read_to_string(repo().join(".github/workflows/release.yml")).unwrap();
    let (_, job) = workflow.split_once("  macos:\n").unwrap();
    let (env, steps) = job.split_once("    steps:\n").unwrap();
    assert!(
        !env.contains("secrets."),
        "job-wide secrets reach cargo and dependencies"
    );
    assert!(
        !env.contains("WB_RELEASE:"),
        "release-only switches would break ad hoc tests"
    );
    let (_, draft) = steps.split_once("  draft-release:\n").unwrap();
    assert!(
        draft
            .lines()
            .take_while(|line| !line.contains("steps:"))
            .any(|line| line.contains("allow_unsigned_macos")),
        "an ad hoc image must never reach a draft release"
    );
}

#[test]
fn macos_trial_runs_the_real_signer_without_creating_a_release() {
    let workflow = std::fs::read_to_string(repo().join(".github/workflows/release.yml")).unwrap();
    for (job, skip) in [
        ("linux", true),
        ("windows", true),
        ("macos", false),
        ("draft-release", true),
    ] {
        let head = workflow
            .split_once(&format!("\n  {job}:\n"))
            .unwrap()
            .1
            .split_once("    steps:")
            .unwrap()
            .0;
        assert_eq!(head.contains("inputs.macos_only != true"), skip, "{job}");
        if job == "macos" {
            assert!(head.contains("environment: macos-signing"));
        }
    }
}
