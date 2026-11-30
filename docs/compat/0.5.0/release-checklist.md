# リリースのチェックリスト — v0.5.0

docs/09 §8.2 の「リリースのチェックリスト」(上の表・v0.2 の表・v0.4 の表・v0.5 の表) と、08 §2.6 の v0.5 の追加ゲート (a)〜(f)、09 §9.2 手順 3。**タグの前に済む行だけ** を載せる。タグの後の結果 (配布物・タグの検証・配布物の受入) は Release のノートに書く。

次の行は `release.yml` が読む (先頭の 1 か所だけ)。

判定コミット: 3e076d9be9771d9c3fd43bca11feee2ffd877f39

- 版: 0.5.0 (正式版。`develop` → `main` で昇格する、docs/09 §9.2 手順 4)
- rc.1 からの変更: 版上げ (#674。workspace の版と CHANGELOG だけ)。`git diff 4327f18 3e076d9` は `docs/compat/`・`docs/perf/` を除くと、11 個の `Cargo.toml` と 2 つの `Cargo.lock` の版の行と、`CHANGELOG.md`・`CHANGELOG.en.md` だけ。rc.1 の判定と記録は [`../0.5.0-rc.1/release-checklist.md`](../0.5.0-rc.1/release-checklist.md)
- **判定の結果: 合格** (すべてのゲートが合格または対象外。PO の判断 2026-11-30 の流用を含む。下書き: Claude)
- 判定した人 / 日付: 下書き: Claude / 2026-11-30。**最終の判定は PO** (この PR のマージをもって確認とする)
- 判定コミットの確認 (`git merge-base --is-ancestor develop <SHA>` と `git merge-base --is-ancestor main <SHA>` が真): [x] (2026-11-30。判定コミットは PR #674 (版上げ) のマージコミットで、`develop` の先頭。`main` (v0.4.0、`abadc9d`) はその祖先なので、`main` の取り込みは要らない)
- 凍結: 判定から昇格・タグまで `develop` への merge を保留する (09 §9.2)。この後に入れてよい変更は `docs/compat/0.5.0/`・`docs/perf/0.5.0/`・`tests/ac-checklist.toml` だけ。ほかを入れたらゲートをやり直す。開いている Dependabot の PR (#639・#640・#641) も保留を続ける。
- 流用 (PO の判断 2026-11-30): 判定コミットで CI・手動の夜間ジョブ (fuzz を除く 1 本)・Linux の自動受入をやり直す。**fuzz は判定コミットで回し直さず**、rc.1 の判定コミットでの 7 ターゲット × 1 時間と、夜間 fuzz の定時の実行 4 回を流用する。**夜間 fuzz の 7 日の観測は v0.5.0 でも求めない** (所見の 2)。性能 (BM)・手の確認・受入は rc.1 の記録を流用する (製品のコードは rc.1 と同じ)。

判定は 合格 / 不合格 / 対象外 (理由) / 保留 (結果待ち) のいずれか。基準機の型番など固有の情報は書かない (docs/11 §9.7)。

## v0.5 の追加ゲート (08 §2.6)

| ゲート | 条件の正本 | 判定 | 根拠 | 確認者 | 日付 |
|---|---|---|---|---|---|
| (a) v0.4 のゲートの続き | 試験とゴールデン、clippy と `missing_docs`、仕様の検査、`CONTRACT_VERSION` は 0。v0.5 の Must の AC (FR-125・FR-405・FR-509・FR-604) に試験かベンチがある | 合格 | 判定コミットの CI (push、全ジョブ成功。PR のときだけ走る `dco`・`pr-source` はスキップ): <https://github.com/evoref/evoeditor/actions/runs/46297474614>。版上げの PR #674 の CI も全 22 ジョブ成功。`CONTRACT_VERSION` は 0。rc.1 から既存のゴールデンの更新は無い。判定コミットの手動実行の proptest 拡張 (`PROPTEST_CASES=10000`) を含む試験 3,944 件がすべて成功: <https://github.com/evoref/evoeditor/actions/runs/46297545639> | Claude (下書き) | 2026-11-30 |
| (b) カバレッジ (NFR-702) | 夜間の coverage の段が、crate 別とモジュール別の下限を満たす。判定コミットで `nightly.yml` を手動実行 | 合格 | 判定コミットの手動実行 (`only=coverage,proptest,audit,crash,soak`): <https://github.com/evoref/evoeditor/actions/runs/46297545639>。eve-core 94.6% (下限 80%)・eve-text 94.7% (90%)・eve-encoding 98.3% (90%)・Undo の履歴 (`history.rs` + `transaction.rs`) 97.1% (90%)。目安: eve-config 93.7% (80%)・eve-platform 92.3% (60%)・eve-tui 93.8% (60%)。結果「coverage: 成功」 | Claude (下書き) | 2026-11-30 |
| (c) 性能 | 基準機の BM が v0.4.0 の判定の記録 (`docs/perf/0.4.0-rc.1/`) から劣化しない。BM-102a は v0.3.0 のコードと交互に測って p50 の差が +10% 以内。BM-125 p99 ≤ 50 ms、BM-103b-finder・BM-103b-search-ws p50 2 / p99 8 ms、BM-204w 0.1 % 未満 | 合格 (rc.1 の記録を流用。BM-102a は所見を書いて v0.6 へ繰り越す。PO の判断 2026-11-26) | [`../../perf/0.5.0-rc.1/summary.md`](../../perf/0.5.0-rc.1/summary.md)。rc.1 からの変更は版の番号と CHANGELOG だけで、BM の経路に入らない。BM-102a の +17.6% は rc.1 の所見の 1 のとおり (#671) | Claude (下書き)、PO の判断 | 2026-11-30 |
| (d) fuzz | 判定コミットで 7 つのターゲットをそれぞれ 1 時間回してクラッシュ 0。夜間 fuzz の直近 **7 日** の観測 | 合格 (rc.1 の記録を流用。判定コミットでは回し直さず、7 日の観測は求めない。PO の判断 2026-11-30、所見の 2) | rc.1 の判定コミット `4327f18` (製品のコードは同じ) で 7 ターゲット × 1 時間がすべてクラッシュ 0 件 (45658708517・45693528748・45720790579)。夜間 fuzz の定時の実行 4 回 (2026-11-26〜11-28 (UTC)) がどれも 7 ターゲットでクラッシュ 0 件 (45736577167・45922799544・46091260005・46201194893)。詳しくは [`../0.5.0-rc.1/release-checklist.md`](../0.5.0-rc.1/release-checklist.md) の (d) | Claude (下書き)、PO の判断 | 2026-11-30 |
| (e) MSRV | CI の `msrv` ジョブ (1.99) が判定コミットで通る | 合格 | 判定コミットの CI の `msrv` ジョブ (上と同じ実行)。rc.1 の配布物で、Rust 1.99.1 での `cargo install --tag v0.5.0-rc.1` も通った (rc.1 の Release のノート) | Claude (下書き) | 2026-11-30 |
| (f) Could (M34) | 判定の条件にしない。入らなかったものは 08 §7 に繰り越しを記録する | 対象外 (判定の条件にしない) | rc.1 と同じ。FR-126 は v0.6 以降へ送った (08 §7、PO の決定 2026-11-25、#658) | Claude (下書き) | 2026-11-30 |

## 09 §8.2 のリリースのチェックリスト

| ゲート | 条件の正本 | 判定 | 根拠 | 確認者 | 日付 |
|---|---|---|---|---|---|
| 要件充足 | 09 §8.2 の v0.5 の表: 01 §5.5 の v0.5 の Must の AC に試験かベンチがある。`cargo xtask trace --version v0.5` の警告で見る | 合格 | 判定コミットの CI の `check` ジョブ (上と同じ実行)。rc.1 から AC と試験の対応は変わらない | Claude (下書き) | 2026-11-30 |
| 性能 | 09 §8.2。BM-1xx/2xx の Must が基準機で目標内 | 合格 (rc.1 の記録を流用。BM-102a は繰り越し) | 上の (c) | Claude (下書き)、PO の判断 | 2026-11-30 |
| 互換 (Windows) | 09 §8.2。Windows Terminal と conhost で手動シナリオ。v0.5 で足した操作 | 合格 (rc.1 の記録を流用) | rc.1 で PO が確かめた (2026-11-29、[`../0.5.0-rc.1/release-checklist.md`](../0.5.0-rc.1/release-checklist.md))。rc.1 の配布物で、再頒布パッケージの無い Windows 11 への手動インストールと起動、SmartScreen と Smart App Control の挙動も確かめた (rc.1 の Release のノート)。0.5.0 の配布物の確認はタグの後に Release のノートに書く | PO | 2026-11-30 |
| 互換 (高コントラスト) | 09 §8.2 の v0.4 の表 | 合格 (rc.1 の記録を流用) | rc.1 で PO が確かめた (2026-11-29)。自動の検査は判定コミットの CI の `check-themes` (上と同じ実行) | PO、Claude (下書き) | 2026-11-30 |
| 互換 (Linux) | 09 §8.2。リリース候補の tar.gz で WSL2 の Windows Terminal と tmux の受入 | 合格 | [`linux-wsl.md`](linux-wsl.md): `cargo xtask accept-linux` の 26 項目すべて ○ (判定コミットで作った tar.gz `59ddf295487f`、2026-11-30)。手の項目は rc.1 の記録を流用 | Claude (下書き)、PO の判断 | 2026-11-30 |
| 互換 (英語 UI) | `cargo xtask i18n` が通り、`--locale en` で日本語が残らない | 合格 | 判定コミットの CI の `i18n` ジョブ (上と同じ実行) | Claude (下書き) | 2026-11-30 |
| 受入 | 09 §8.2。L7 の Must 項目と、NFR-601 の 3 名の簡易テスト | 合格 (v0.2.0 の記録を流用。PO の判断 2026-11-26) | rc.1 と同じ ([`../0.2.0-rc.1/acceptance.md`](../0.2.0-rc.1/acceptance.md)) | Claude (下書き)、PO の判断 | 2026-11-30 |
| データ保全 | 09 §8.2。kill テスト・往復コーパスなど | 合格 | 判定コミットの CI の `test (windows)`・`test (linux)`・`e2e`・`e2e (linux)` (上と同じ実行) | Claude (下書き) | 2026-11-30 |
| データ保全 (Unix) | Unix の kill テスト (Linux CI) と、判定コミットでの LazyFS のクラッシュ一貫性 (`only=crash`) が ext4 / xfs / btrfs で合格 | 合格 | Unix の kill テストは判定コミットの CI の `test (linux)` (上と同じ実行)。LazyFS のクラッシュ一貫性は判定コミットの手動実行 (上の (b) と同じ実行) で ext4・xfs・btrfs とも 13 件すべて合格 | Claude (下書き) | 2026-11-30 |
| 安全 (ワークスペース設定) | 09 §8.2 の v0.5 の表: NFR-502 AC-1 と FR-705 AC-2 / AC-3 の試験が通る。所有者の検査は Windows と Linux の両方の CI で走る | 合格 | 判定コミットの CI の `test (windows)`・`test (linux)` (上と同じ実行) | Claude (下書き) | 2026-11-30 |
| セキュリティ (依存) | `cargo audit` / `deny advisories` がクリーン | 合格 | 判定コミットの CI の `deps` ジョブ (上と同じ実行)。夜間の `cargo audit` と deny advisories は、判定コミットの手動実行 (上の (b) と同じ実行) で 本体 (184 crate) と `fuzz/` (103 crate) の両方で成功 (RustSec の 1,589 件で照合。警告なし) | Claude (下書き) | 2026-11-30 |
| セキュリティ (リリース前の確認) | 09 §8.2 の (a) DLL の検索順、(b) UNC パス | 合格 | (a) 判定コミットの CI の `build-release-smoke` (上と同じ実行)。(b) rc.1 で PO が確かめた (2026-11-29)。rc.1 から変更なし | Claude (下書き)、PO | 2026-11-30 |
| fuzz | 09 §8.2 の v0.5 の表 | 合格 (rc.1 の記録を流用。PO の判断 2026-11-30) | 上の (d) | Claude (下書き)、PO の判断 | 2026-11-30 |
| 長時間 (観察) | BM-306 の 1 時間の soak の推移を所見に書く (ゲートにしない) | 観察済み | 判定コミットで 60 分: RSS 29.4 → 31.1 MiB (傾きからの増加 -0.4 MiB)、入力 → Frame の p99 0.259 → 0.257 ms、「平坦」 (上の (b) と同じ実行) | Claude | 2026-11-30 |
| MSRV | CI の `msrv` ジョブが判定コミットで通る | 合格 | 上の (e) | Claude (下書き) | 2026-11-30 |
| 契約 | `CONTRACT_VERSION` は 0 のまま。`eve-view` への追加は `#[non_exhaustive]` の型への変種と、構造体への `Vec` / `Option` のフィールドの追加だけ (C2) | 合格 | rc.1 から `eve-view` の変更なし (版の番号を除く)。`CONTRACT_VERSION` は 0 | Claude (下書き) | 2026-11-30 |
| 依存 | C を含む依存 0 (`cargo xtask check-deps`) | 合格 | 判定コミットの CI の `deps` ジョブ (上と同じ実行)。rc.1 から依存の追加は無い | Claude (下書き) | 2026-11-30 |
| ドキュメント | README・CHANGELOG・生成リファレンスが最新。英語版 | 合格 | CHANGELOG の `[0.5.0] - 2026-11-30` (ja / en、#674)。rc.1 の内容を `[0.5.0]` に移し、rc.1 の節は要約にした (0.4.0 と同じ形)。生成リファレンスは判定コミットの CI の `check` ジョブ (上と同じ実行) | Claude (下書き) | 2026-11-30 |
| ライセンス・名称 | 12 §3.8 の LR-1 と LR-4 | 合格 | rc.1 から変更なし。依存の追加は無い。`THIRD-PARTY-NOTICES.md` は最新 (判定コミットでの `dist` の検査、2026-11-30) | Claude (下書き) | 2026-11-30 |
| 未決事項の解消 | 当該版の Must に影響する OQ がすべて回答済み (08 §5) | 合格 | rc.1 と同じ | Claude (下書き) | 2026-11-30 |

## 所見・例外

1. **rc.1 の所見の引き継ぎ**: BM-102a の劣化 (v0.6 で直す、#671)、計測の道具の不具合 2 件 (#669・#670)、一式の自動の判定の「不合格」2 行、測っていない参考値は、[`../0.5.0-rc.1/release-checklist.md`](../0.5.0-rc.1/release-checklist.md) の所見のとおりで、0.5.0 で変わらない。BM-102a の繰り越し (08 §7) は、昇格の後の `spec` の PR で記録する。
2. **fuzz を判定コミットで回し直さず、夜間 fuzz の 7 日の観測も求めない**: 09 §8.2 の v0.5 の表と 08 §2.6 の (d) は、判定コミットでの 7 ターゲット × 1 時間と、夜間 fuzz の直近 7 日の観測を求める。**PO の判断 (2026-11-30)**: rc.1 の判定コミット (製品のコードは同じ) での 1 時間 × 7 と、夜間 fuzz の定時の実行 4 回 (どれもクラッシュ 0 件) で通す。rc.1 の所見の 7 で「7 日の観測は v0.5.0 のゲートまでに満たす」としていたのを、この判断で取り消す。
3. **Smart App Control の結果**: rc.1 の配布物で、Smart App Control が有効な環境で zip の exe と `cargo install` の exe の両方が起動した (rc.1 の Release のノート)。05 §18.2a の「要確認」を README と既知の制約 (01 §4.6) に書くのは、昇格の後の `spec` の PR で行う。
4. **CHANGELOG の日付**: `[0.5.0]` の日付は、昇格の見込みの日 (2026-11-30) を版上げで入れた。判定の後は CHANGELOG を変えられないため (0.4.0 と同じ)。
5. **昇格の後の作業**: 0.5.0 の `main` を `develop` に取り込む PR (人、merge commit)、保留している Dependabot の PR、上の 1・3 の `spec` の PR、#669・#670 の `fix`。
6. **このファイルの「Claude (下書き)」の判定**: 最終の判定は PO。この PR のマージをもって PO の確認とする。
