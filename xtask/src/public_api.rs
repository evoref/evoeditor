//! 公開 API の検査 (docs/09 §7 R8・§7.1、OQ-157)。CI の `semver-checks` と `public-api` のジョブ (docs/09 §6.2) が呼ぶ。
//!
//! - `cargo xtask api-semver --base <rev> [--release] [--out FILE]`: `cargo semver-checks` のゲート。対象の crate を基準と比べ、
//!   docs/12 §4.1 の範囲の破壊的変更があれば、`CHANGELOG.md` の Unreleased の「外部の消費者向け移行手順」に、その crate の名を書いた
//!   行を同じ変更で足していることを求める。`--release` (`develop` → `main` の PR) では版の上げ幅で判定する
//!   (`0.y` の `y` 上げなら通し、パッチ版の破壊的変更は移行手順があっても失敗にする)。
//! - `cargo xtask api-diff --base <rev> --toolchain <nightly-日付> [--out FILE]`: `cargo public-api` の一覧の差分の報告。差分では失敗しない。
//!
//! どちらも既定の feature だけで見る (`test-hooks` の口は公開 API に数えない)。

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::util::{cargo_target_dir, read_text, run_capture, workspace_root};

/// 対象の crate と、互換を見る型 (docs/12 §4.1)。`None` は crate の公開 API のすべて。
/// `Some` の crate では、並べた型の項目だけをゲートに掛け、ほかは報告にとどめる。
const SCOPE: [(&str, Option<&[&str]>); 5] = [
    ("eve-view", None),
    (
        "eve-config",
        // 合成した設定と、その公開キーの値の型
        Some(&[
            "Config",
            "Resolved",
            "BackspaceUnit",
            "ColorMode",
            "DefaultEncoding",
            "DefaultLineEnding",
            "ExternalChangePolicy",
            "IndentUnit",
            "LineNumberMode",
            "Locale",
            "Osc52Policy",
            "SearchCase",
            "ShowWhitespace",
            "TabLineMode",
            "ThemeBackground",
            "WrapIndent",
            "WrapMode",
        ]),
    ),
    ("eve-core", Some(&["Editor"])),
    ("eve-host", Some(&["Frontend", "Host", "HostMsg"])),
    (
        "eve-testkit",
        Some(&[
            "HeadlessFrontend",
            "CellOccupancy",
            "Harness",
            "HarnessBuilder",
            "MemFs",
            "ManualClock",
            "ManualJobSpawner",
        ]),
    ),
];

/// `pub` の増加をレビュー項目にする crate (docs/02 §4.3 R8)。
const REVIEWED: [&str; 2] = ["eve-view", "eve-core"];

/// C2 の「追加のみ」で許す変更に当たる検査。構造体には C3 まで `#[non_exhaustive]` を付けず、変種にも付けていないので、
/// フィールドの追加が破壊的変更として出る (docs/02 §8.4、OQ-177)。最後の 1 つは、変種を途中に足すと後ろの番号がずれて出る
/// (番号は契約に含めない。docs/09 §7.1)。
const C2_ADDITIONS: [&str; 3] = [
    "constructible_struct_adds_field",
    "enum_struct_variant_field_added",
    "enum_no_repr_variant_discriminant_changed",
];

/// `CHANGELOG.md` の見出し (docs/09 §7.1)。
const MIGRATION_HEADING: &str = "### 外部の消費者向け移行手順";

/// `cargo semver-checks` の終了コード: 検査は終わり、違反がある (それ以外の失敗は検査が終わっていない)。
const EXIT_VIOLATIONS: i32 = 100;

/// 要約に出す一覧の行の上限 (GitHub のジョブの要約の大きさの上限は 1 MiB)。
const MAX_LISTED: usize = 400;

/// 1 件の違反の扱い。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// docs/12 §4.1 の範囲の破壊的変更
    Breaking,
    /// C2 で許す追加 (報告だけ)
    C2Addition,
    /// 範囲の外 (報告だけ)
    OutOfScope,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Violation {
    krate: &'static str,
    /// semver-checks の検査の ID (`enum_missing` など)
    lint: String,
    item: String,
    verdict: Verdict,
}

/// 判定の基準。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// 作業の PR: 破壊的変更には移行手順が要る。開発中の版は直近のリリースの版のままなので、版では判定しない (docs/11 §9.1)
    Work,
    /// リリースの PR: 版の上げ幅で判定する
    Release,
}

/// `cargo semver-checks --color never` の標準出力から、失敗した検査の ID と項目を取り出す (警告は数えない)。
fn parse_failures(stdout: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut lint: Option<String> = None;
    let mut in_items = false;
    for line in stdout.lines() {
        if let Some(head) = line.strip_prefix("--- ") {
            in_items = false;
            lint = head
                .strip_prefix("failure ")
                .and_then(|r| r.split_once(':'))
                .map(|(id, _)| id.to_owned());
        } else if line == "Failed in:" {
            in_items = true;
        } else if in_items
            && let Some(id) = &lint
            && let Some(item) = line.strip_prefix("  ")
        {
            out.push((id.clone(), item.trim().to_owned()));
        }
    }
    out
}

/// spec: 09 §7.1, 12 §4.1, 02 §8.4
fn verdict(lint: &str, item: &str, types: Option<&[&str]>) -> Verdict {
    let mut words = item.split(|c: char| !c.is_alphanumeric() && c != '_');
    if types.is_some_and(|t| !words.any(|w| t.contains(&w))) {
        Verdict::OutOfScope
    } else if C2_ADDITIONS.contains(&lint) {
        Verdict::C2Addition
    } else {
        Verdict::Breaking
    }
}

/// `CHANGELOG.md` の Unreleased の「外部の消費者向け移行手順」の箇条書きの行。
fn migration_notes(changelog: &str) -> BTreeSet<&str> {
    changelog
        .lines()
        .map(str::trim_end)
        .skip_while(|l| *l != "## [Unreleased]")
        .skip(1)
        .take_while(|l| !l.starts_with("## "))
        .skip_while(|l| *l != MIGRATION_HEADING)
        .skip(1)
        .take_while(|l| !l.starts_with("### "))
        .filter(|l| l.starts_with("- "))
        .collect()
}

/// docs/12 §4.1 の範囲の破壊的変更がある crate。
fn broken_crates(violations: &[Violation]) -> BTreeSet<&'static str> {
    violations
        .iter()
        .filter(|v| v.verdict == Verdict::Breaking)
        .map(|v| v.krate)
        .collect()
}

/// `broken` のうち、基準から足した移行手順の行に名前が無いもの。
fn missing_notes(
    broken: &BTreeSet<&'static str>,
    base_changelog: &str,
    changelog: &str,
) -> Vec<&'static str> {
    let old = migration_notes(base_changelog);
    let new = migration_notes(changelog);
    let added: Vec<&str> = new.difference(&old).copied().collect();
    broken
        .iter()
        .copied()
        .filter(|k| !added.iter().any(|l| l.contains(k)))
        .collect()
}

/// 1 crate を `cargo semver-checks` に掛ける。
fn semver_check(
    krate: &'static str,
    types: Option<&[&str]>,
    base: &str,
    gate: Gate,
) -> Result<Vec<Violation>, String> {
    let mut cmd = Command::new("cargo");
    cmd.args(["semver-checks", "--color", "never", "--default-features"])
        .args(["--package", krate, "--baseline-rev", base]);
    if gate == Gate::Work {
        cmd.args(["--release-type", "minor"]);
    }
    let out = cmd
        .current_dir(workspace_root())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("cargo semver-checks を実行できません: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    print!("{stdout}");
    if out.status.success() {
        return Ok(Vec::new());
    }
    if out.status.code() != Some(EXIT_VIOLATIONS) {
        return Err(format!(
            "{krate}: cargo semver-checks の検査が終わりませんでした ({})",
            out.status
        ));
    }
    let found = parse_failures(&stdout);
    if found.is_empty() {
        return Err(format!(
            "{krate}: cargo semver-checks は違反を報告しましたが、出力から項目を読めません (出力の形が変わった)"
        ));
    }
    Ok(found
        .into_iter()
        .map(|(lint, item)| Violation {
            krate,
            verdict: verdict(&lint, &item, types),
            lint,
            item,
        })
        .collect())
}

/// `lines` を、上限までの囲みにする。
fn fenced(lang: &str, lines: &[String]) -> String {
    let mut md = format!("```{lang}\n");
    for l in lines.iter().take(MAX_LISTED) {
        let _ = writeln!(md, "{l}");
    }
    if lines.len() > MAX_LISTED {
        let _ = writeln!(md, "… ほか {} 行", lines.len() - MAX_LISTED);
    }
    md.push_str("```\n\n");
    md
}

fn semver_summary(violations: &[Violation]) -> String {
    let mut md = String::from("## cargo semver-checks (docs/09 §7.1)\n\n");
    if violations.is_empty() {
        md.push_str("破壊的変更はありません。\n");
    }
    for (kind, title) in [
        (
            Verdict::Breaking,
            "外部の消費者の依存範囲 (docs/12 §4.1) の破壊的変更",
        ),
        (
            Verdict::C2Addition,
            "フィールドと変種の追加 (C2 で許す追加。報告だけ)",
        ),
        (
            Verdict::OutOfScope,
            "範囲の外の公開 API の破壊的変更 (報告だけ)",
        ),
    ] {
        let lines: Vec<String> = violations
            .iter()
            .filter(|v| v.verdict == kind)
            .map(|v| format!("{} [{}] {}", v.krate, v.lint, v.item))
            .collect();
        if !lines.is_empty() {
            let _ = writeln!(md, "### {title}: {} 件\n", lines.len());
            md.push_str(&fenced("text", &lines));
        }
    }
    md
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// 要約を `--out` のファイルに書く (無ければ何もしない)。
fn write_out(args: &[String], md: &str) -> Result<(), String> {
    let Some(path) = flag(args, "--out").map(PathBuf::from) else {
        return Ok(());
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&path, md).map_err(|e| format!("{}: {e}", path.display()))
}

/// spec: 09 §7.1
pub fn run_semver(args: &[String]) -> Result<(), String> {
    let base = flag(args, "--base").ok_or("--base <rev> を指定してください")?;
    let gate = if args.iter().any(|a| a == "--release") {
        Gate::Release
    } else {
        Gate::Work
    };
    println!("▶ api-semver (基準 {base}、{gate:?})");
    let mut violations = Vec::new();
    for (krate, types) in SCOPE {
        violations.extend(semver_check(krate, types, &base, gate)?);
    }
    let md = semver_summary(&violations);
    println!("\n{md}");
    write_out(args, &md)?;

    let additions = violations
        .iter()
        .filter(|v| v.verdict == Verdict::C2Addition)
        .count();
    if additions > 0 && std::env::var_os("GITHUB_ACTIONS").is_some() {
        println!(
            "::warning title=公開 API の追加 (C2)::他の crate の組み立てや分解に響く追加が {additions} 件あります。計画した追加で、既定のある型 (Vec / Option / Default) かを確かめてください (docs/02 §8.4。一覧はジョブの要約)"
        );
    }

    let broken = broken_crates(&violations);
    if broken.is_empty() {
        return Ok(());
    }
    if gate == Gate::Release {
        return Err(format!(
            "パッチ版に破壊的変更があります: {broken:?}。`y` を上げた版で出すか、変更を戻してください (docs/09 §7.1、12 §4.2)"
        ));
    }
    let old = run_capture(Command::new("git").args(["show", &format!("{base}:CHANGELOG.md")]))?;
    let new = read_text(&workspace_root().join("CHANGELOG.md"))?;
    let missing = missing_notes(&broken, &old, &new);
    if missing.is_empty() {
        println!("  移行手順が CHANGELOG.md にある。OK");
        return Ok(());
    }
    Err(format!(
        "外部の消費者の依存範囲に破壊的変更があります: {missing:?}。追加だけの形に直すか、CHANGELOG.md の Unreleased の\n\
         「{MIGRATION_HEADING}」に、crate の名を書いた行 (例 `- eve-view: …`) をこの変更で足してください (docs/09 §7.1、11 §9.3)"
    ))
}

/// 基準の worktree。落とすときに外す (途中で失敗しても残さない)。
struct BaseTree(PathBuf);

impl BaseTree {
    fn add(dir: PathBuf, rev: &str) -> Result<Self, String> {
        let tree = Self(dir);
        tree.remove();
        run_capture(
            Command::new("git")
                .args(["worktree", "add", "--detach"])
                .arg(&tree.0)
                .arg(rev),
        )?;
        Ok(tree)
    }

    fn remove(&self) {
        let _ = Command::new("git")
            .args(["worktree", "remove", "--force"])
            .arg(&self.0)
            .current_dir(workspace_root())
            .stderr(Stdio::null())
            .status();
    }
}

impl Drop for BaseTree {
    fn drop(&mut self) {
        self.remove();
    }
}

/// `root` の `krate` の公開 API の一覧 (1 行 1 項目。自動実装と derive の実装は除く)。
fn list_api(
    root: &Path,
    krate: &str,
    toolchain: &str,
    target: &Path,
) -> Result<BTreeSet<String>, String> {
    let out = run_capture(
        Command::new("rustup")
            .args(["run", toolchain, "cargo", "public-api"])
            .args(["-sss", "--color", "never", "-p", krate, "--manifest-path"])
            .arg(root.join("Cargo.toml"))
            .env("CARGO_TARGET_DIR", target),
    )?;
    if out.trim().is_empty() {
        return Err(format!(
            "{krate}: cargo public-api の一覧が空です (対象の crate には必ず公開 API がある)"
        ));
    }
    Ok(out.lines().map(str::to_owned).collect())
}

/// 差分の一覧 (変更した項目は、消した行と足した行の対で出る)。差が無ければ空。
fn diff_lines(old: &BTreeSet<String>, new: &BTreeSet<String>) -> Vec<String> {
    old.difference(new)
        .map(|l| format!("-{l}"))
        .chain(new.difference(old).map(|l| format!("+{l}")))
        .collect()
}

/// spec: 09 §7 (R8)
pub fn run_diff(args: &[String]) -> Result<(), String> {
    let base = flag(args, "--base").ok_or("--base <rev> を指定してください")?;
    let toolchain =
        flag(args, "--toolchain").ok_or("--toolchain <nightly-日付> を指定してください")?;
    println!("▶ api-diff (基準 {base}、{toolchain})");
    let work = cargo_target_dir().join("api-diff");
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let tree = BaseTree::add(work.join("src"), &base)?;
    let target = work.join("target");

    let mut md = String::from(
        "## cargo public-api の差分 (docs/09 §7 R8)\n\n| crate | 足した行 | 消した行 |\n|---|---|---|\n",
    );
    let mut details = String::new();
    for (krate, _) in SCOPE {
        let old = list_api(&tree.0, krate, &toolchain, &target)?;
        let new = list_api(&workspace_root(), krate, &toolchain, &target)?;
        let lines = diff_lines(&old, &new);
        let added = lines.iter().filter(|l| l.starts_with('+')).count();
        let _ = writeln!(md, "| `{krate}` | {added} | {} |", lines.len() - added);
        if !lines.is_empty() {
            let _ = writeln!(details, "### {krate}\n");
            details.push_str(&fenced("diff", &lines));
        }
        if added > 0 && REVIEWED.contains(&krate) && std::env::var_os("GITHUB_ACTIONS").is_some() {
            println!(
                "::notice title=公開 API の変更 ({krate})::足した行が {added} 行あります。レビューで確かめてください (docs/09 §7 R8。一覧はジョブの要約)"
            );
        }
    }
    md.push('\n');
    md.push_str(&details);
    println!("\n{md}");
    write_out(args, &md)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.51.0 の出力の形 (`src/check_release.rs` の `print_triggered_lint`)。
    const OUTPUT: &str = "\n--- failure inherent_method_missing: pub method removed or renamed ---\n\nDescription:\nA publicly-visible method or associated fn is no longer available.\n        ref: https://doc.rust-lang.org/cargo/reference/semver.html#item-remove\n       impl: https://example.invalid/lints/inherent_method_missing.ron\n\nFailed in:\n  Editor::foo, previously in file /w/crates/eve-core/src/editor/mod.rs:12\n  Keymap::bar, previously in file /w/crates/eve-core/src/editor/keys.rs:3\n\n--- warning x_added: something ---\n\nDescription:\nd\n\nFailed in:\n  Editor::w in file a.rs:1\n\n--- failure constructible_struct_adds_field: f ---\n\nDescription:\nd\n\nFailed in:\n  field Frame.panels in /w/crates/eve-view/src/frame.rs:9\n";

    #[test]
    fn 失敗した検査の項目だけを読み取る() {
        let got = parse_failures(OUTPUT);
        let ids: Vec<&str> = got.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "inherent_method_missing",
                "inherent_method_missing",
                "constructible_struct_adds_field"
            ]
        );
        assert!(got[0].1.starts_with("Editor::foo"), "{got:?}");
        let actual = parse_failures("");
        assert!(actual.is_empty(), "{actual:?}");
    }

    #[test]
    fn 範囲の外と_c2_の追加はゲートに掛けない() {
        let core = Some(&["Editor"][..]);
        let cases = [
            (
                "inherent_method_missing",
                "Editor::foo, previously in file /w/editor/mod.rs:1",
                core,
                Verdict::Breaking,
            ),
            // 型の名の一部・小文字のパスでは当たらない
            (
                "struct_missing",
                "struct eve_core::EditorState, previously in file /w/editor/mod.rs:1",
                core,
                Verdict::OutOfScope,
            ),
            (
                "enum_missing",
                "enum eve_view::Effect, previously in file /w/a.rs:1",
                None,
                Verdict::Breaking,
            ),
            (
                "constructible_struct_adds_field",
                "field Frame.panels in /w/frame.rs:9",
                None,
                Verdict::C2Addition,
            ),
            (
                "enum_struct_variant_field_added",
                "field details_first of variant OverlayModel::Confirm in /w/frame.rs:9",
                None,
                Verdict::C2Addition,
            ),
            (
                "constructible_struct_adds_private_field",
                "field Frame.x in /w/frame.rs:9",
                None,
                Verdict::Breaking,
            ),
        ];
        for (lint, item, types, want) in cases {
            assert_eq!(verdict(lint, item, types), want, "{lint}: {item}");
        }
    }

    #[test]
    fn 移行手順は_unreleased_に足した_crate_の名のある行だけを認める() {
        let base = "# 変更履歴\n\n## [Unreleased]\n\n### 外部の消費者向け移行手順\n\n- eve-view: 前の変更\n\n## [0.5.1]\n";
        let broken = BTreeSet::from(["eve-config", "eve-view"]);
        // 前からある行だけでは足りない
        assert_eq!(
            missing_notes(&broken, base, base),
            ["eve-config", "eve-view"]
        );
        let one = base.replace(
            "- eve-view: 前の変更\n",
            "- eve-view: 前の変更\n- eve-view: 今の変更\n",
        );
        assert_eq!(missing_notes(&broken, base, &one), ["eve-config"]);
        let both = one.replace("今の変更\n", "今の変更\n- eve-config: 今の変更\n");
        let actual = missing_notes(&broken, base, &both);
        assert!(actual.is_empty(), "{actual:?}");
        // 別の見出し・リリース済みの版に足した行は数えない
        let elsewhere = base.replace(
            "## [0.5.1]\n",
            "### 修正\n\n- eve-view: x\n\n## [0.5.1]\n\n### 外部の消費者向け移行手順\n\n- eve-view: y\n- eve-config: z\n",
        );
        assert_eq!(
            missing_notes(&broken, base, &elsewhere),
            ["eve-config", "eve-view"]
        );
    }

    #[test]
    fn 差分は消した行と足した行を並べる() {
        let set = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<BTreeSet<_>>();
        assert_eq!(
            diff_lines(&set(&["a", "b"]), &set(&["b", "c"])),
            ["-a", "+c"]
        );
        let actual = diff_lines(&set(&["a"]), &set(&["a"]));
        assert!(actual.is_empty(), "{actual:?}");
    }

    /// 対象の crate の並びは docs/12 §4.1 の表の crate と同じ。
    // spec: 12 §4.1
    #[test]
    fn 対象の_crate_は_12_の_4_1_の表と同じ() {
        let doc = read_text(&workspace_root().join("docs/12-licensing-distribution.md"))
            .expect("docs/12 はリポジトリにある");
        let listed: BTreeSet<&str> = doc
            .lines()
            .skip_while(|l| !l.starts_with("### 4.1 "))
            .take_while(|l| !l.starts_with("### 4.2 "))
            .filter_map(|l| l.strip_prefix("| `"))
            .filter_map(|l| l.split_once('`'))
            .map(|(name, _)| name)
            .collect();
        assert_eq!(listed, SCOPE.iter().map(|(k, _)| *k).collect());
    }

    /// 型の改名や設定のキーの追加で `SCOPE` が古くなると、違反が黙って「範囲の外」になる。
    #[test]
    fn 範囲の型は実在し_設定のキーの型を含む() {
        // まだ無い型 (ヘッドレスの参照レンダラと一緒に入れる、docs/09 §3.4)
        const NOT_YET: [&str; 1] = ["CellOccupancy"];
        for (krate, types) in SCOPE {
            let src: String = crate::util::rust_files(&workspace_root().join("crates").join(krate))
                .iter()
                .map(|f| read_text(f).expect("crate のソースは UTF-8 で読める"))
                .collect();
            // マクロで定義する型もあるので、名前が語として現れることだけを見る
            let words: BTreeSet<&str> = src
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .collect();
            for t in types.unwrap_or_default() {
                assert!(
                    words.contains(t) || NOT_YET.contains(t),
                    "{krate} に {t} が無い"
                );
            }
        }

        let config = read_text(&workspace_root().join("crates/eve-config/src/config.rs"))
            .expect("config.rs はリポジトリにある");
        let keys = config
            .lines()
            .skip_while(|l| !l.starts_with("config_keys! {"))
            .take_while(|l| *l != "}")
            .filter(|l| !l.trim_start().starts_with("//"))
            .filter_map(|l| l.split_once(": ")?.1.split_once(" = "))
            .flat_map(|(ty, _)| ty.split(|c: char| !c.is_alphanumeric()))
            .filter(|w| w.starts_with(|c: char| c.is_ascii_uppercase()))
            .filter(|w| !["Option", "Vec", "String"].contains(w))
            .collect::<BTreeSet<_>>();
        assert!(keys.contains("WrapMode"), "{keys:?}");
        let listed = SCOPE[1].1.unwrap_or_default();
        let missing: Vec<&&str> = keys.iter().filter(|k| !listed.contains(k)).collect();
        assert!(
            missing.is_empty(),
            "SCOPE の eve-config に無い: {missing:?}"
        );
    }
}
