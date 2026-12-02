# 02. アーキテクチャ (Architecture)

| 項目 | 内容 |
|---|---|
| 文書ID | 02-architecture |
| 状態 | ドラフト |
| 前提 | [00-overview](00-overview.md) / [01-requirements](01-requirements.md) |
| 決定記録 | [10-decisions](10-decisions.md) (本書の判断は ADR 番号で参照) |
| 正本 | 構造・境界型・Ports・スレッドモデル・緊急退避・Proposal 型など、複数文書にまたがる概念の名前と意味 ([§12.3](#123-正本マップ-本書が正本の概念)) |

> 本書のコード片は **仕様説明のための擬似コード (Rust 風)** であり、そのまま実装する API ではない。ただし [§12.3](#123-正本マップ-本書が正本の概念) で「02 が正本」とした型・規則は、**名前と意味の正本** であり、03〜07 は再定義せず参照する (変更が必要なら先に本書を改訂する)。境界型 (`eve-view`) の変更は [§8.4](#84-境界型の契約と凍結段階) の手続きに従う。その他のフィールドの追加・細部の型は詳細設計で確定してよい。
>
> 本書の判断のうち PO の判断を要するものは OQ 番号を付けて「(提案、OQ-<番号>)」と記す。ADR の状態は [10](10-decisions.md) が正。版 (v0.1〜v1.0、v1.L、v1.X) の定義は [08](08-roadmap.md)。

---

## 目次

1. [目的とスコープ](#1-目的とスコープ)
2. [全体像](#2-全体像)
3. [アーキテクチャ上の主要判断 (要約)](#3-アーキテクチャ上の主要判断-要約)
4. [crate 構成 (Cargo workspace)](#4-crate-構成-cargo-workspace)
5. [状態モデル](#5-状態モデル)
6. [コマンド / アクション駆動設計](#6-コマンド--アクション駆動設計)
7. [入力抽象 (Key / Mouse / Text / IME)](#7-入力抽象-key--mouse--text--ime)
8. [状態と描画の分離 (ViewModel)](#8-状態と描画の分離-viewmodel)
9. [イベントループとスレッドモデル](#9-イベントループとスレッドモデル)
10. [拡張点 (Extension Points) とプラグイン方針](#10-拡張点-extension-points-とプラグイン方針)
11. [エラー処理・パニック・ログ](#11-エラー処理パニックログ)
12. [後続文書との責務境界](#12-後続文書との責務境界)
13. [主要クレート選定](#13-主要クレート選定)
14. [性能設計の要点](#14-性能設計の要点)
15. [セキュリティ境界](#15-セキュリティ境界)
16. [frontend 境界チェックリスト](#16-frontend-境界チェックリスト)
17. [AI 連携に適した開発構成](#17-ai-連携に適した開発構成)

---

## 1. 目的とスコープ

本書は evoeditor の **構造 (何をどこに置くか)** と **境界 (誰が何を知ってよいか)** を定める。各モジュール内部のアルゴリズム・データ構造の詳細は後続文書に委ねる ([§12](#12-後続文書との責務境界))。

本書が満たすべき要件の主なもの:

- G4 / NFR-406 / NFR-701: core のヘッドレス化とフロントエンド分離
- NFR-1xx / NFR-2xx / NFR-3xx: 応答性・巨大ファイル・メモリ・異常終了 (UI スレッドを止めず、際限なく増えるものを作らない構造)
- FR-601: 全操作のコマンド化
- ADR-0038: 公開 crate に外部の消費者があっても境界が保てること
- ADR-0028: 公開面は v0.1 で形を決め、内部構造は v0.1 では最小にする
- ADR-0033: AI コーディング支援と人間が並行して開発しやすい構造
- [01 §4.4](01-requirements.md#44-v01-で残す拡張点-先行投資): 後の版で足す機能 (分割・複数カーソル・LSP・AI・プラグイン・駆動 API) の拡張点

## 2. 全体像

### 2.1 レイヤ図

```
┌──────────────────────────────────────────────────────────────────────┐
│ Binaries          evoeditor (TUI) : 引数解析のみ                         │
├──────────────────────────────────────────────────────────────────────┤
│ Host              eve-host : Composition Root の共通部                 │
│                   (設定読込・Ports 注入・ワーカー・受信口・メインループ・  │
│                    Effect 実行・EmergencySnapshot・シグナル・ログ)       │
│                   Frontend trait を定義                                 │
├───────────────────────────────┬──────────────────────────────────────┤
│ Frontends (Frontend を実装)   │ Services (任意・後の版)                │
│  eve-tui  ratatui/crossterm   │  eve-syntax (v0.6) tree-sitter        │
│  (駆動 API: eve-protocol、v0.2〜)│  eve-lsp    (v1.L) LSP client [async] │
│                               │  eve-ai     (v1.L) LLM bridge [async] │
├───────────────────────────────┴──────────────────────────────────────┤
│ Core (headless, sync, deterministic)                                  │
│  eve-core : EditorState / Document / View / Command / Keymap /        │
│             Transaction・Undo / Job 管理 / Frame 生成 / Query /       │
│             Ports(trait)                                              │
├──────────────────────────────────────────────────────────────────────┤
│ Foundations                                                           │
│  eve-text     : rope・位置変換・書記素・表示幅・ChangeSet               │
│  eve-encoding : 文字コード判定・デコード・照合・不正バイトのエスケープ    │
│  eve-view     : 境界型 (InputEvent / Frame / Style / Effect / CommandId │
│                 / Capabilities / EditorEvent / Proposal)               │
│  eve-config   : 設定スキーマ・読込・検証・キーマップ定義・テーマ解決     │
├──────────────────────────────────────────────────────────────────────┤
│ Platform Adapters                                                     │
│  eve-platform : FS(原子的保存)・パス・監視・秘密情報 等                │
│                 (core の Ports trait を実装) + Host 部品 (クリップボード・ │
│                 コンソールハンドラ・所有者のみの作成・緊急退避の書込・  │
│                 緊急の端末復元)                                        │
└──────────────────────────────────────────────────────────────────────┘
          依存は原則「上 → 下」。core は Host / Frontends / Services / Platform を知らない。
```

### 2.2 実行時の構成要素

```mermaid
flowchart LR
    subgraph Main["メインスレッド (Editor ループ)"]
        Loop["Host<br/>(eve-host: run / step)"] -->|InputEvent / JobResult| Core["eve-core::Editor<br/>(唯一の可変状態)"]
        Core -->|Frame| Render["Frontend<br/>(eve-tui)"]
        Core -->|Effect| Loop
    end
    Input["入力スレッド<br/>(TUI: 端末読取)"] -->|HostMsg| Loop
    IoW["io ワーカー<br/>(読込・保存・metadata)"] -->|HostMsg::Job| Loop
    BgW["bg ワーカー (遅延生成)<br/>(検索・スワップ)"] -->|HostMsg::Job| Loop
    Sig["シグナル / コンソール /<br/>セッション終了の受信"] -->|退避を直接書く| Emg["EmergencySnapshot<br/>(文書ごとのスロット)"]
    Sig -->|HostMsg::Signal| Loop
    Watcher["ファイル監視 (v0.5)"] -->|HostMsg::Fs| Loop
    Async["非同期ランタイム (v1.L)<br/>tokio: LSP / AI"] -->|HostMsg::Service| Loop
    Core -.->|JobRequest + Snapshot| IoW
    Core -.->|JobRequest + Snapshot| BgW
    Core -.->|ServiceRequest| Async
    Loop -.->|公開| Emg
```

要点:

- **EditorState は 1 スレッド (メインスレッド) だけが所有する。** ロック (Mutex/RwLock) で共有しない。
- 他スレッドへは **不変スナップショット** (rope の O(1) clone) とリクエストを渡し、結果は **メッセージ** で受け取る。
- core 自身はスレッドもランタイムも生成しない。生成は Host (`eve-host` + frontend) が行い、core には `JobSpawner` などの Port 越しに依頼させる ([§9](#9-イベントループとスレッドモデル))。
- TUI とヘッドレス参照レンダラは同じ `eve-host` を使い、違いは `Frontend` trait の実装だけにする ([§9.2](#92-メインループ-擬似コード))。

## 3. アーキテクチャ上の主要判断 (要約)

| # | 判断 | ADR | 状態 |
|---|---|---|---|
| 1 | core はヘッドレスで、端末/OS API に依存しない | [ADR-0002](10-decisions.md#adr-0002-core--frontend-の厳密分離) | 確定 |
| 2 | Cargo workspace を Foundations / Core / Host / Frontends・Services / Platform / bin に分割。`eve-encoding` と `eve-host` を独立 crate にする | [ADR-0003](10-decisions.md#adr-0003-cargo-workspace-と-crate-分割) | 確定 |
| 3 | テキストは ropey を `TextStorage` 抽象越しに使う | [ADR-0004](10-decisions.md#adr-0004-テキストバッファのデータ構造) | 確定 (S-02 の最終判定) |
| 4 | TUI は ratatui + crossterm | [ADR-0005](10-decisions.md#adr-0005-tui-ライブラリ) | 確定 (S-06 / S-07 の判定) |
| 5 | 単一所有のメインループ + 固定 2 本の std スレッドワーカー (v0.6 から構文のレーン 1 本を足す)。受信口は上限なしで生産側がまとめる。async (tokio) は LSP/AI の内側に閉じ込める | [ADR-0006](10-decisions.md#adr-0006-スレッドモデルと-async-境界) | 確定 |
| 6 | 全操作を名前空間付き CommandId + 型付き引数で表現し、呼び出し元と権限を照合する | [ADR-0007](10-decisions.md#adr-0007-コマンド駆動設計) | 確定 |
| 7 | core が「テキスト領域はレイアウト済みセルグリッド、UI 部品は意味的モデル」の ViewModel を生成 | [ADR-0008](10-decisions.md#adr-0008-viewmodel-による描画分離) | 確定 |
| 8 | 内部文字列は UTF-8、位置の正準表現はバイトオフセット | [ADR-0009](10-decisions.md#adr-0009-内部文字コード-utf-8-と入出力時変換) / [ADR-0010](10-decisions.md#adr-0010-位置の正準表現) | 確定 |
| 9 | 文書変更はすべて Transaction 経由 (Origin 付き) | [ADR-0007](10-decisions.md#adr-0007-コマンド駆動設計) / [ADR-0013](10-decisions.md#adr-0013-ai-連携の基本方針) | ADR-0007 は確定、ADR-0013 は提案中 |
| 10 | v0.x ではプラグインなし。外部からの操作は駆動 API (Stage D)、外部プラグインは v1.X で外部プロセス + JSON-RPC を第一候補 | [ADR-0014](10-decisions.md#adr-0014-拡張プラグイン機構の方針) / [ADR-0032](10-decisions.md#adr-0032-拡張点の追加と駆動-api-stage-d) | ADR-0032 は確定、ADR-0014 は提案中 |
| 11 | core はメインスレッドで I/O (stat/canonicalize 含む) を行わない (起動時の設定読込は例外)。FileSystem Port の正本は本書 §4.5 | [ADR-0020](10-decisions.md#adr-0020-core-はメインスレッドで-io-を行わないfilesystem-port-の正本は-02) | 確定 |
| 12 | クリップボードは Effect 経路 (Port にしない)。文字列化は Host のワーカー | [ADR-0021](10-decisions.md#adr-0021-クリップボードは-effect-経路) | 確定 |
| 13 | キーマップ解決の意味論 (Text/Key、チョード、競合、`mod`) は core に置き本書 §7.2 が正本 | [ADR-0022](10-decisions.md#adr-0022-キーマップ解決の意味論) | 確定 |
| 14 | 緊急退避は `EmergencySnapshot` (文書ごとのスロット) から受信スレッドが直ちに書く | [ADR-0023](10-decisions.md#adr-0023-緊急退避は-emergencysnapshot-から別スレッドで書く) | 確定 (S-11 の判定) |
| 15 | 既定テーマは TrueColor。縮退段 (256 / 16 / mono) の Style を事前に計算し、core が段を選んで Style を解決する (v0.1 の組込みテーマが明示するのは truecolor と mono の 2 段で、256 / 16 は truecolor の値からの自動近似。01 FR-513、07 §8) | [ADR-0027](10-decisions.md#adr-0027-既定テーマは-truecolor縮退段を明示する) | 確定 |
| 16 | CommandId カタログと設定キー・既定値の正本は 07 | [ADR-0025](10-decisions.md#adr-0025-commandid-カタログと設定キーの正本は-07) | 確定 |
| 17 | レガシー文字コードの保存は encode→decode 照合 (v0.1) + 復号専用文字の保持方式 (v0.4) | [ADR-0026](10-decisions.md#adr-0026-レガシー文字コード保存の黙示置換検出と保持方式) | 確定 (S-01 の判定) |
| 18 | リリース最優先の段階リリース。公開面は v0.1 で決め、内部構造は最小にする | [ADR-0028](10-decisions.md#adr-0028-リリース最優先の段階リリース) | 確定 |
| 19 | `eve-host` + `Frontend` trait。境界型は `#[non_exhaustive]` + 契約版 + 凍結段階。frontend-parity CI (ヘッドレス参照レンダラと TUI を比較。v0.1 はヘッドレス参照レンダラまでで、Frame JSON ゴールデンと parity の CI ジョブは TUI 完成時のレビューで作る) | [ADR-0030](10-decisions.md#adr-0030-eve-host-と-frontend-trait境界型の契約と凍結段階) | 確定 (ユーザー回答) |
| 20 | 安定性・性能のための簡略化と危険箇所の是正 | [ADR-0031](10-decisions.md#adr-0031-安定性性能のための簡略化と危険箇所の是正) | 確定 |
| 21 | 拡張点 X16〜X24 (External 主体、EditorEvent、Query、Proposal 型の移動、権限フック等) と駆動 API | [ADR-0032](10-decisions.md#adr-0032-拡張点の追加と駆動-api-stage-d) | 確定 |
| 22 | AI 連携に適した開発構成 (規範行 ID・`spec:`・spec-index・シナリオ DSL・ヘッドレス駆動・モジュール所有境界) | [ADR-0033](10-decisions.md#adr-0033-ai-連携に適した開発構成) | 確定 |
| 23 | ローカル LLM を一級市民とする。既定は外部の `llama-server` 等へのループバック HTTP 接続、子プロセスとしての管理はオプトイン、プロセス内推論はしない | [ADR-0034](10-decisions.md#adr-0034-ローカル-llm-を一級市民とする接続方式) | 一部提案中 (方針と接続形態の既定は確定 (ユーザー回答、OQ-129)。方式の細目 OQ-128 / OQ-133 は提案中) |
| 24 | LLM の能力モデル (`LlmCaps`) と、サーバのトークナイザでの予算計算・先頭を固定したプロンプトによるキャッシュ再利用・制約付きの構造化出力・1 スロット前提の要求スケジューラ。core から見た AI は `AiService` のままで、これらは eve-ai の内部 | [ADR-0035](10-decisions.md#adr-0035-llm-の能力モデルとキャッシュを活かすプロンプト構築) | 提案中 |
| 25 | **公開 crate の外部の消費者**: core・TUI・ヘッドレスを OSS で公開する。外部の消費者が依存してよい公開 crate を限り (§4.1)、境界型の互換は契約版で守る。core は frontend を知らない | [ADR-0038](10-decisions.md#adr-0038-公開-crate-の外部の消費者と寄稿の方針) | 確定 (ユーザー回答) (Apache-2.0 単独の OSS、寄稿は DCO、外部の消費者の依存範囲と契約の運用) |
| 26 | **v0.1 の範囲の整合と先行投資の縮小**: 01 を版の正本とし、最初の利用者が v0.1 にいない拡張点は型・名前の予約に留める (駆動 API の実装、`EditSummary` の生成、C3 の固定等は後の版) | [ADR-0039](10-decisions.md#adr-0039-v01-の範囲の整合と先行投資の縮小) | 確定 (ユーザー回答) |
| 27 | **v0.1 の最小核**: 単一文書 (文書の集合は内部で残す、§5.1)・UI は日本語のみ (MessageKey の外部化は残す)・Windows のみ出荷 (core は OS 非依存を保ち、Unix の実装は出荷する版、§4.7) | [ADR-0042](10-decisions.md#adr-0042-v01-の最小核-案-lwindows-のみの出荷日本語のみの-ui) | 確定 (ユーザー回答) |
| 28 | Windows のビルドは C ランタイムを静的にリンクする (`+crt-static`。`.cargo/config.toml` に書く、§13 / §17.1) | — | 確定 (ユーザー回答) |

## 4. crate 構成 (Cargo workspace)

### 4.1 crate 一覧

crate の接頭辞 `eve-` と bin の名前 `evoeditor` は [OQ-01](10-decisions.md#oq-01-正式名称とバイナリ名) で確定 (ユーザー回答)。「版」は最初に必要になる版。

| crate | 種別 | 版 | 責務 | 主な外部依存 (案) | 禁止事項 | 禁止 crate |
|---|---|---|---|---|---|---|
| `eve-text` | lib | v0.1 | rope ラッパ (`TextStorage`)、位置変換 (byte ⇔ char ⇔ UTF-16 (v1.L) ⇔ 行/桁)、書記素・単語境界、表示幅と **幅危険書記素の分類**、`ChangeSet` (挿入/削除の合成・逆変換・位置写像)、`Range`/`Selection` (データと写像・正規化) | ropey, unicode-segmentation, unicode-width | 他の `eve-*` crate への依存、I/O | `ratatui`, `crossterm`, `tokio`, `reqwest`, `hyper`, `windows-sys`, `libc`, `eve-encoding`, `eve-view`, `eve-config`, `eve-core`, `eve-platform`, `eve-host`, `eve-tui`, `eve-protocol`, `eve-syntax`, `eve-lsp`, `eve-ai`, `eve-testkit`, `eve-docs-tables` |
| `eve-encoding` | lib | v0.1 | 文字コード判定 (BOM・UTF-16 パターン・ISO-2022-JP のエスケープ・UTF-8 妥当性・推定)、チャンク単位のデコード / エンコード、**encode→decode 照合** (黙示置換の検出)、区分 B (復号専用文字) の検出 (v0.1) と保持方式 (v0.4)、不正バイトの PUA エスケープ。入出力は `&[u8]` チャンク → `&str` + メタ情報 | encoding_rs, chardetng | 他の `eve-*` crate への依存、I/O、`Document` への依存 | `ratatui`, `crossterm`, `tokio`, `reqwest`, `hyper`, `windows-sys`, `libc`, `eve-text`, `eve-view`, `eve-config`, `eve-core`, `eve-platform`, `eve-host`, `eve-tui`, `eve-protocol`, `eve-syntax`, `eve-lsp`, `eve-ai`, `eve-testkit`, `eve-docs-tables` |
| `eve-view` | lib | v0.1 | core ⇔ frontend の **境界型** のみ: `InputEvent`, `KeyEvent`, `Frame` (ViewModel), `Style`/`Color`, `Effect`, `CommandId`, `Capabilities`, `EditorEvent`, `Proposal`/`Hunk` (データ), `Query`/`Answer`, `CONTRACT_VERSION`、緊急の端末復元に渡す平文の型 (`RawTermHandle(usize)` / `SavedTermMode` / `TermRestoredFlag`。eve-platform と eve-tui の両方から見えるようにここに置く、§9.2)。境界型が参照する **ID 型** (`DocumentId` / `ViewId` / `WindowId` / `Revision` / `ViewRevision` / `ProposalId` / `AiRequestId` / `HunkId` / `ChoiceId` / `ClipboardHandleId` / `ClipboardToken` / `ClientId` / `PluginId` 等。一覧は §12.2) もここで定義する ([§12.2](#122-境界をまたぐ型の所有者))。enum は v0.1 から `#[non_exhaustive]`、struct は C3 から ([§8.4](#84-境界型の契約と凍結段階)、提案、OQ-177。`RawTermHandle` と `TermRestoredFlag` は C3 の後も対象外の公開タプル struct、§9.2) | なし (serde は optional feature。**v0.x の配布ビルドでは無効**。テスト・駆動 API 用。**公開 cargo feature は `serde` の 1 つだけで、既定は無効 (`default = []`)**。追加・改名は公開 crate の semver と契約版 (§8.4) で扱う。確定 (ユーザー回答)、OQ-120。配布ビルドで有効になる条件は下の「cargo feature」の注) | ロジック、他の `eve-*` crate への依存 | `ratatui`, `crossterm`, `tokio`, `reqwest`, `hyper`, `windows-sys`, `libc`, `eve-text`, `eve-encoding`, `eve-config`, `eve-core`, `eve-platform`, `eve-host`, `eve-tui`, `eve-protocol`, `eve-syntax`, `eve-lsp`, `eve-ai`, `eve-testkit`, `eve-docs-tables` |
| `eve-config` | lib | v0.1 | 設定スキーマ、既定値、TOML 読込・マージ (v0.1 はユーザー層のみ。`--config` は v0.2、言語別・ワークスペースは v0.5)、検証、キーマップ定義の解析 (書式は v0.1 で確定、ファイル読込は v0.2)、**テーマ解決** (4 段の Style 表の事前計算と、省略された段の近似。v0.1 の組込みテーマは truecolor と mono を明示し、256 / 16 は近似で埋める)、同梱の言語ファイルの解析と検証 (v0.1 は `ja` のみ)、ユーザーの言語ファイルの検査と同梱の表への重ね合わせ・ファイル由来の文字列の無害化 (v0.4、07 §17.4 / §4.3) | eve-text (v0.4。言語ファイルの検査の書記素と表示幅、07 §17.4 の検査 3・5・9), serde, toml, globset (v0.5), regex (遅延コンパイル), toml_edit (書き戻し、v0.5), schemars (optional、スキーマ生成) | ファイル I/O (内容文字列を受け取る)、core 依存、起動経路での正規表現コンパイル (言語定義の `first_line` は io のジョブ `PrecompileLanguages` で組む。正規表現は `OnceLock` に置くので、ジョブが組んでいる最中に主スレッドが判定で同じ正規表現を使うと組み終わるまで待ち、ジョブより先に要れば主スレッドが組む。07 §9.6 の段 2 の細目) | `ratatui`, `crossterm`, `tokio`, `reqwest`, `hyper`, `windows-sys`, `libc`, `eve-core`, `eve-platform`, `eve-host`, `eve-tui`, `eve-protocol`, `eve-syntax`, `eve-lsp`, `eve-ai`, `eve-testkit`, `eve-docs-tables` |
| `eve-core` | lib | v0.1 | `Editor` ファサード、`EditorState`、Document/View/Layout、View への Selection 格納と Motion、Transaction/Undo、Command レジストリと実行 (権限判定フック)、キーマップ解決 (§7.2)、検索、Job 管理、Frame 生成、`Query` 応答、`EditorEvent` の発行、**Ports (trait) 定義**、`ThreadGuard` の印と検査関数 `assert_not_main_thread_fs()` (§4.4)。モジュール所有境界は [§4.6](#46-eve-core-のモジュール所有境界) | eve-text, eve-encoding, eve-view, eve-config, regex (v0.1 は大文字小文字を区別しないリテラル検索の経路だけで使う。正規表現の検索は v0.2、03 §12.3), regex-syntax (v0.4 の M24 から。検索語の構文木の書き換えと、一致がまたぐ行の数の上限の計算。`regex` の依存として既に入っている crate で、数は増えない。03 §12.3.1), memchr, twox-hash | 端末クレート、tokio、直接の OS API (std::fs 含む。Port 経由) | `ratatui`, `crossterm`, `tokio`, `reqwest`, `hyper`, `windows-sys`, `libc`, `eve-platform`, `eve-host`, `eve-tui`, `eve-protocol`, `eve-syntax`, `eve-lsp`, `eve-ai`, `eve-testkit`, `eve-docs-tables` |
| `eve-platform` | lib | v0.1 (Windows の実装のみ。Unix の実装は macOS / Linux を出荷する版、§4.7) | Ports の実装: ファイル読み書き (原子的保存・権限維持)、パス正規化、設定/状態ディレクトリ、ファイル監視 (v0.5)、外部プロセス起動 (v0.5)、資格情報ストア (v1.L)。**Host 側部品** (eve-host が呼ぶ安全な関数。`unsafe` と OS API はこの crate の中に閉じる、R5): `ClipboardProvider` (core には注入しない、§6.3)、コンソールイベントの受信 (`SetConsoleCtrlHandler` の登録と、受けたイベントを eve-host のコールバックへ渡す部分)、所有者のみの DACL (Unix は 0600 / 0700) でのファイル・ディレクトリの作成、緊急退避の書込 (`std::fs` を直接使う。§11.2.1)、緊急の端末復元 `emergency_restore(handle, bytes, saved_mode, restored)` (受信スレッドが使う。§9.6)、Windows のセッション終了通知受信 (§11.2.1、v0.2)、Unix のシグナル受信 (macOS / Linux を出荷する版) | eve-core (Port の trait と型), eve-view (`emergency_restore` が受け取る平文の型 `RawTermHandle` / `SavedTermMode` / `TermRestoredFlag`、§9.2), windows-sys (ディレクトリの解決は自前で行う。05 §7.2), libc と signal-hook (Unix の実装と同時), 純 Rust のハッシュ (§13.7), notify (v0.5), process-wrap または windows-sys 直接 (v0.5), keyring (v1.L)。arboard は v0.1 では採用せず v0.2 以降の選択肢 (OQ-111) | UI ロジック | `ratatui`, `crossterm`, `eve-host`, `eve-tui`, `eve-testkit`, `eve-docs-tables` |
| `eve-host` | lib | v0.1 | **Composition Root の共通部**: 設定読込、Port 実装の注入、`JobSpawner` 実装 (固定 2 ワーカー。v0.6 から構文のレーンを足す、§9.1)、単一受信口 `HostMsg`、メインループ (`Host::run()` と `Host::step(msg)`)、Effect ディスパッチ、`EmergencySnapshot` の公開と緊急退避の起動 (書込そのものは eve-platform の Host 部品を呼ぶ)、シグナル/コンソール/セッション終了の受信後の処理 (v0.1 は Windows のコンソールイベント。セッション終了通知は v0.2、Unix のシグナルは macOS / Linux を出荷する版。OS API の呼出しは eve-platform の Host 部品)、パニックハンドラ、ログ (自前の最小購読者)。**`Frontend` trait** と、Host を作るときに渡すものをまとめた **`HostInit`** を定義 ([§9.2](#92-メインループ-擬似コード)) | eve-core, eve-view, eve-config, eve-platform, arc-swap (`EmergencySnapshot` のスロット、§11.2.1) | 編集ロジック、端末クレート、`unsafe` (R5) | `ratatui`, `crossterm`, `eve-tui`, `eve-testkit`, `eve-docs-tables` |
| `eve-tui` | lib | v0.1 | `Frontend` の TUI 実装: 端末の初期化/復元、入力の正規化 (Unix は自前の VT 解析 `vt_input`、Windows は自前の `ReadConsoleInputW` ループ → `InputEvent`、連続 Text の集約。ADR-0005 の改訂)、`Frame` → ratatui Buffer 描画、端末能力と色深度の判定、256 / 16 段への色の近似表 (04 §12.3)、OSC 52 書込 (v0.2) | ratatui, crossterm, unicode-segmentation (編集面の Span を書記素ごとのセルに分ける。幅の関数は持たない) | 編集ロジック (core にあるべきもの) | `eve-testkit`, `eve-docs-tables` |
| `evoeditor` (bin) | bin | v0.1 | 引数解析と `eve_host::Host::new(args)?.run(&mut TuiFrontend::new())` だけ (`Host::new(args)` は本番の部品で組み立てる `HostBuilder::new(args).build()` の短縮、§9.2。設定読込は `Host::new`、`Frontend::init` → Editor 構築 → 入力開始の順序は `Host::start` の中、§9.2 / §9.5) | lexopt (案), anyhow | ビジネスロジック | `eve-testkit`, `eve-docs-tables` |
| `eve-protocol` | lib (dev) | v0.2 以降 (dev。ADR-0039) | 駆動 API ([§10.5](#105-駆動-api-stage-d)) の JSON-RPC の型とフレーミング (`Content-Length`)。eve-view の serde 型を運ぶ。sidecar モードと、その上の MCP サーバの写像 (v1.L-b 候補、06 §3.5)。外部プラグインのプロトコル (v1.X、§10.3) も本 crate に足す (プラグイン用に別の crate を作らない)。配布同梱は OQ-120 | eve-view (feature `serde`), serde, serde_json | 編集ロジック | `ratatui`, `crossterm`, `eve-core`, `eve-platform`, `eve-host`, `eve-tui`, `eve-testkit`, `eve-docs-tables` |
| `eve-testkit` | lib (公開。テスト用で、本番コードは依存しない) | v0.1 | ヘッドレス駆動ハーネス、Fake Ports (`MemFs`、偽クリップボード、`ManualClock`、`ManualJobSpawner`、§4.4)、Frame のスナップショット比較、`VirtualScreen` (TUI)、**ヘッドレス参照レンダラ** (`HeadlessFrontend`: `Frontend` trait のテスト用実装。Frame から直接 `CellOccupancy` を作り、TUI との parity の比較相手になる、§8.4)、`CellOccupancy` の比較、シナリオ DSL ランナー (v0.2。v0.1 は Rust の Harness)、`ThreadGuard` を使う検査モード (§4.4)。外部の消費者も正確な版で固定して使える公開 crate として publish する (§4.1 の注、12 §4.1) | proptest, serde・toml (シナリオ DSL の読み込み、v0.2) | 本番コードからの依存 | — |
| `eve-docs-tables` | lib (dev、`publish = false`) | v0.1 | docs の Markdown の表を 11 §8.5 の機械可読の規則 (見出し・列名・列の順) で読む小さな lib。利用者は **`xtask`、`eve-tui` の dev 依存、`eve-core` の dev 依存** の 3 つ (`xtask` は `check-deps --docs`・`i18n`・`check-themes`、`eve-tui` は横取り表の到達性検査、`eve-core` はコマンドカタログ等の表との突合。09 §6.2 の `docs-tables`) | なし (std のみ) | 本番コードからの依存、他の `eve-*` crate への依存 | `eve-text`, `eve-encoding`, `eve-view`, `eve-config`, `eve-core`, `eve-platform`, `eve-host`, `eve-tui`, `eve-protocol`, `eve-syntax`, `eve-lsp`, `eve-ai`, `eve-testkit` |
| `eve-test-helpers` | bin (dev、`publish = false`、feature なし) | v0.1 | テスト用の補助プロセス: `save` (実 FS で 1 回保存し、test-hooks の切断点で強制終了する。保存の kill テスト)、`rescue` (緊急退避の書き手で退避し、`kill_before_rescue_sync` で強制終了する。退避の kill テスト)、`console-event` (別コンソールから CTRL_C / CTRL_BREAK を送る) と `clip-delay` (クリップボードの応答を遅らせる)。feature `test-hooks` のビルドのテスト (09 §3.4 / §3.6) からだけ使い、配布物に入れない | eve-core・eve-platform (feature `test-hooks`)・eve-text・eve-view、windows-sys (補助プロセスの中だけ) | 本番コードからの依存、配布物への同梱 | — |
| `xtask` | bin (dev、`publish = false`) | v0.1 | 開発用のタスクの入口 (`cargo xtask <サブコマンド>`。サブコマンドの一覧と版の正本は 11 §1)。依存規則の検査 (`check-deps`、§4.3)、docs の表の突合 (`i18n` / `check-themes`)、コーパスと生成リファレンス (v0.3) の生成、ベンチ (`eve-bench`) と夜間ジョブの起動。Windows と Linux の両方でビルドする (§4.7) | eve-docs-tables、`cargo metadata` の出力の解析、配布 zip の作成・検査 (`dist`) のための `zip`・`sha2` | 本番コードからの依存、配布物への同梱 | — |
| `eve-syntax` | lib | v0.6 | tree-sitter による解析・ハイライト (構文選択は v1.L。字下げ (FR-803) は言語定義の規則で決め、この crate を使わない)。core の `SyntaxProvider` trait を実装 | tree-sitter, 各言語文法 (版を固定。C のコードを含む。[ADR-0015](10-decisions.md#adr-0015-シンタックスハイライト方式)・NFR-207) | frontend 依存 | `ratatui`, `crossterm`, `eve-tui`, `eve-lsp`, `eve-ai`, `eve-testkit`, `eve-docs-tables` |
| `eve-lsp` | lib | v1.L | LSP クライアント (プロセス管理・JSON-RPC・位置変換)。core の `LanguageService` trait を実装 | tokio, lsp-types (案) | frontend 依存 | `ratatui`, `crossterm`, `eve-tui`, `eve-syntax`, `eve-ai`, `eve-testkit`, `eve-docs-tables` |
| `eve-ai` | lib | v1.L | AI プロバイダ抽象と **ローカル LLM アダプタ** (`llama-server` ネイティブ / OpenAI 互換。能力検出・サーバのトークナイザでの予算計算・キャッシュを活かすプロンプト構築・FIM・制約付き出力・要求スケジューラ)、管理モードのサーバ起動要求 (実行は `ProcessRunner`)、プロンプト構築、秘密情報の伏字化、Proposal 生成 (差分計算)、監査ログ。詳細は 06 | tokio, HTTP クライアント (feature `ai`: TLS なしのループバック HTTP、`ai-remote`: rustls を追加), serde_json, eve-protocol (外部プロセス系 (ACP クライアント・MCP クライアント、v1.X) の JSON-RPC の配管とフレーミングを共用する。06 §3) | frontend 依存、文書の直接変更、`std::fs` / `std::process` (R7)、推論エンジン (llama.cpp 等) へのリンク (ADR-0034) | `ratatui`, `crossterm`, `eve-tui`, `eve-syntax`, `eve-lsp`, `eve-testkit`, `eve-docs-tables` |

> **ベンチ**: ベンチマーク (09 §5 の BM-xxx) は **crate を作らず**、各 crate の `benches/` に置く (`eve-testkit/benches/bm_*` = ヘッドレスの core、`evoeditor/benches/bm_pty` = 疑似端末越しの計測、`eve-text` / `eve-platform` の `benches/`)。実行と集計は `xtask bench` (11 §1)。本体からは依存しない。v0.1 の計画の `eve-bench` crate は作らなかった (2026-11-04 に仕様を実装に合わせた)。

> **禁止 crate 列**: その crate から (推移的にも) 到達してはならない crate を完全な crate 名で列挙した機械可読の列で、リポジトリ直下の `deps-policy.toml` の禁止リストと 1:1 に対応する (書式は 11 §8.5、検査は 09 §7 の `xtask check-deps --docs`)。`ratatui` / `crossterm` / `tokio` / `reqwest` / `hyper` / `windows-sys` / `libc` を持たない core 系は `eve-text` / `eve-encoding` / `eve-view` / `eve-config` / `eve-core` の 5 つ (R1)。**対象は normal 依存だけ** で、dev 依存 (`[dev-dependencies]`) は対象外とする (`eve-testkit` / `eve-docs-tables` を禁止 crate に載せた crate も、dev 依存としては使ってよい。例: `eve-core` と `eve-tui` の dev 依存の `eve-docs-tables`、§4.2 の点線)。§4.3 の R1〜R11 の依存の検査も同じ (09 §7)。`禁止事項` 列は説明の文で、突合しない。workspace 内で依存してよい crate (§4.2 の辺) は `deps-policy.toml` の許可リストで別に検査する (09 §7)。

> **cargo feature**: `test-hooks` (パニック注入コマンド `internal.debug_panic`、保存途中 kill フック、`--bench-*` 隠しフラグ、検索の行の窓の核の大きさと連結の上限を試験から小さくする口 `SearchTuning` (v0.4 の M24 の (4)。既定の値より大きくはできない、03 §12.3.1)。09 §3) は eve-core / eve-host / eve-platform に置き、**配布ビルドでは無効**。`bench-trace` (tracing-subscriber / tracing-chrome による計測。span を JSON lines で `EVE_TRACE_FILE` に出す、§11.3) も配布ビルドでは無効。**計測用ビルド** = release プロファイル + `test-hooks` + `bench-trace` (09 §5 のベンチはこのビルドで測る)。`headless` (bin、駆動 API) は v0.2 以降に dev のみで入れる (ADR-0039、配布同梱は OQ-120)。`eve-encoding` の `legacy` (Shift_JIS 等。無効にすると UTF-8/16 のみ、組込み用途で依存を減らす)、`ai` / `lsp` (tokio 系の分離、§9.4)、`ai-remote` (クラウド用の TLS。ローカル LLM だけを使うビルドは TLS 依存を含まない、ADR-0034)。
>
> **配布ビルドで `eve-view` の `serde` が有効になる条件**: (a) 駆動 API (sidecar モードを含む) を配布ビルドに同梱すると決めた場合 (OQ-120。v0.x は同梱しない (確定、2026-11-20)。1.0 以降は駆動 API の実装と S-21 の後に判断。06 の MCP サーバ (v1.L-b 候補) はこれを前提にする)、(b) feature `ai` を有効にしたビルド (v1.L 以降。eve-ai → eve-protocol → eve-view の `serde`)。どちらにも当たらない v0.x の配布ビルドでは無効で、`xtask check-deps` が検査する (09)。

> crate 数は「境界を型で強制したい箇所」と「1 作業者 (人間または AI エージェント) の作業集合として独立させたい箇所」に絞った。`eve-text` / `eve-encoding` / `eve-view` を core から分けるのは、(1) テキスト層・文字コード層を単独でベンチ・fuzz・再利用したい、(2) frontend が core 内部型に触れず境界型だけに依存できるようにする、ため。frontend (`eve-tui`) が直接依存するのは `eve-view` と `eve-host` だけで (§4.2 の図の矢印のとおり)、**参照してよいのは `eve-host` の `Frontend` / `Host` / `HostMsg`** とする。`eve-core` には直接依存しない (dev 依存を除く。eve-tui の統合テストは `eve-core` を dev 依存にする、09 §6.2 の `docs-tables`・§4.2 の図の `dev` の点線。`Frontend` は `Frame` / `Effect` / `InputEvent` (eve-view) だけを受け渡すので `Editor` を要しない。`eve-core` へは `eve-host` を通して推移的に届くだけ)。`eve-config` と `eve-platform` には依存しない (設定は `FrontendConfig` で受け取る、§9.2)。

> **Port の trait の crate (提案、OQ-191)**: Port の trait (`FileSystem` / `Clock` / `JobSpawner` / `Paths`、§4.4 / §4.5) とその型 (`FsPath` / `FsError` / `FileMeta` / `SaveOptions` / `CancelToken` / `ReplacingCount` 等) を、`eve-core` から小さな lib `eve-ports` (依存は `eve-view` だけ。ロジックを持たない) に分ける。`eve-platform` は今は Port を実装するためだけに最大の crate の `eve-core` に依存しており (§4.2)、`eve-core` を変えるたびに `eve-platform` と `eve-host` を作り直すことになる。分ければ `eve-platform` → `eve-ports` だけになり、`eve-core` の変更が OS の実装に波及しない (偽 Port を持つ `eve-testkit` も同じ)。`eve-core` は `eve-ports` を再公開し、Port の正本は本書のまま (定義する crate だけが変わる)。crate は 1 つ増えるが、上の 2 つの基準 (境界を型で強制する・作業集合として独立させる) の両方に当たるので、crate 数として過剰ではない。分けない場合の代替は 10 の OQ-191 に置く。

> **外部の消費者の依存範囲** ([ADR-0038](10-decisions.md#adr-0038-公開-crate-の外部の消費者と寄稿の方針)): 公開 crate を外部の消費者が使う場合は、正確な版または git のタグで固定して使う。依存してよい範囲の正本は [12 §4.1](12-licensing-distribution.md#41-外部の消費者が依存してよい範囲) で、`eve-host` (`Frontend` / `Host` / `HostMsg` の公開部分)・`eve-view` (境界型すべて)・`eve-config` (解決済み設定の型)・`eve-core` の公開ファサード (`Editor`)・`eve-testkit` (テスト部品: `HeadlessFrontend` / `CellOccupancy` / Harness / 偽 Port。dev 依存として正確な版で固定して使う) だけである。`eve-platform` と `eve-docs-tables` は含めない (Port の実装と Host 部品は `eve-host` を通して使う)。`eve-docs-tables` は `publish = false`。`eve-platform` は `eve-host` の normal 依存なので、`eve-host` を crates.io に公開するときは依存順で一緒に公開する (09 §9.2 の手順 11) が、外部の消費者が直接依存してよい範囲 (公開 API) には含めず、semver の互換を約束しない内部用の crate として扱う (crate の説明に明記する。提案、OQ-20)。この範囲が外部の消費者に対する **公開 API** になり、互換の規則は [12 §4](12-licensing-distribution.md#4-公開-api-の安定性-外部の消費者) (契約版の並行期間、crates.io での 0.x の扱い。外部の消費者は正確な版か git タグで固定)。公開 crate に frontend 別の分岐を書かない。

### 4.2 依存グラフ

```mermaid
flowchart TD
    bin["evoeditor (bin)"] --> host["eve-host"]
    bin --> tui["eve-tui"]
    host --> core["eve-core"]
    host --> platform["eve-platform"]
    host --> config["eve-config"]
    host --> view["eve-view"]
    host -. "v0.6〜" .-> syntax["eve-syntax"]
    host -. "v1.L〜" .-> lsp["eve-lsp"]
    host -. "v1.L〜" .-> ai["eve-ai"]
    host -. "dev" .-> proto["eve-protocol"]
    tui --> host
    tui --> view
    platform --> core
    platform --> view
    syntax --> core
    lsp --> core
    ai --> core
    ai --> proto
    proto -- "feature serde" --> view
    bench["ベンチ (各 crate の benches/、dev)"] -. "dev" .-> testkit["eve-testkit (dev)"]
    testkit -. "dev" .-> host
    xtask["xtask (dev)"] -. "dev" .-> doctables["eve-docs-tables (dev, publish=false)"]
    tui -. "dev-dependencies" .-> doctables
    tui -. "dev" .-> core
    core -. "dev-dependencies" .-> doctables
    helpers["eve-test-helpers (bin, dev, publish=false)"]
    core --> text["eve-text"]
    core --> enc["eve-encoding"]
    core --> view
    core --> config
    config -- "v0.4〜" --> text
```

### 4.3 依存規則 (CI で機械的に検査する)

| 規則 | 内容 | 根拠 |
|---|---|---|
| R1 | `eve-core`, `eve-text`, `eve-encoding`, `eve-view`, `eve-config` は ratatui / crossterm / tokio / reqwest に (推移的にも) 依存しない。`eve-host` も端末クレートに依存しない | ADR-0002, ADR-0006, ADR-0030 |
| R2 | Service (`eve-syntax`, `eve-lsp`, `eve-ai`) 同士は相互依存しない。連携は core の trait/メッセージ経由 | 交換可能性 |
| R3 | `eve-core` は `std::fs` / `std::process` / `std::net` を直接使わない (Port 経由)。`std::thread` も `Instant::now` も使わない (JobSpawner / Clock 経由) | テスト容易性・決定性 |
| R4 | `eve-view` は外部依存ゼロ (serde のみ optional)。公開 cargo feature は `serde` の 1 つだけ (既定は無効: `default = []`)。feature の追加・改名は公開 crate の semver と契約版 (§8.4) の変更として扱う (確定 (ユーザー回答)、OQ-120) | 境界型の安定性 / 駆動 API |
| R5 | `unsafe` は `eve-platform` / `eve-tui` の FFI 部分のみに限定 (`#![forbid(unsafe_code)]` を他 crate に付与。`eve-host` も含む)。OS API を要する Host の処理 (コンソールハンドラの登録、所有者のみの DACL での作成、緊急退避の書込、緊急の端末復元 (`emergency_restore`)、セッション終了通知、シグナル) は `eve-platform` が安全な関数 (Host 部品) として提供し、`eve-host` はそれを呼ぶだけにする | NFR-704 |
| R6 | 新規外部依存は ADR または依存追加チェックリスト ([§13.0](#130-依存追加の評価基準)) を通す。推移的依存の総数と C を含む依存の有無を CI で監視する (NFR-207)。依存のライセンス・禁止依存・既知の脆弱性は cargo-deny と cargo-audit で CI 検査する (NFR-507、09 §6.2) | NFR-706, NFR-207, NFR-507 |
| R7 | `eve-ai` は `std::fs` (自身の監査ログ書込を除く) / `std::process` を使わない。ファイル内容は core から受け取る (v1.L) | 06 AI-INV-3、P2 |
| R8 | 公開 API の増加を検知する: `cargo public-api` の差分を CI に出し、`eve-view` / `eve-core` の `pub` の増加はレビュー項目にする (v0.6 から。それまでは `pub(crate)` を既定とする規約のみ) | ADR-0030, ADR-0033 |
| R9 | frontend crate の PR は `eve-core` / `eve-view` / `eve-config` のファイルを変更しない。必要なら契約変更要求 ([§8.4](#84-境界型の契約と凍結段階)) を先に出す。CI は変更ファイル集合と PR ラベル (`area:tui` 等) の整合を検査する (CI の検査 (area-check) は v0.2。v0.1 はレビューで確認) | ADR-0030 |
| R10 (案) | `eve-encoding` の normal 依存は `encoding_rs` と `chardetng` のみ (dev 依存は対象外)。文字コード処理に別の外部 crate を足すときは本規則を先に改訂する | §13.4、NFR-207 |
| R11 (案) | `std::thread::spawn` (と `thread::Builder`) を使ってよいのは `eve-host` のみ。例外は [§9.1](#91-スレッド一覧-adr-0006) の表に載るスレッド (`eve-tui` の入力スレッド、`eve-platform` のクリップボードの所有者ウィンドウ (Windows)・クリップボードのコマンドの入出力 (Unix)・緊急の端末復元の使い捨てスレッド・セッション終了通知・ファイル監視・標準入力の読取 `eve-stdin` (v0.4)) で、許可する crate とファイルを列挙して検査する。`eve-host` が作るのも §9.1 の表のもの (`io` / `bg`、ログ、クリップボード取得の使い捨てスレッド) に限る。作業スレッドは `JobSpawner` の固定 2 本 (`io` / `bg`) と、標準入力を読む間だけの `eve-stdin-job` (v0.4。ADR-0006 の改訂、OQ-219 の 8) と、構文のレーン `syntax` (v0.6 の M40)・外部コマンド 1 回ごとの使い捨てのスレッド (v0.6 の M42) (どちらも ADR-0006 の改訂、2026-12-03) だけとし、他の手段でワーカーを増やさない (クリップボードの文字列化も `bg` で行う) | ADR-0006、§9.1 |
| R12 | `eve-core` の単体テスト (`src/` の中の `#[cfg(test)]`) は `eve-testkit` を使わない。`eve-testkit` は `eve-core` に依存するので、`src/` の中のテストから使うと、テスト用にビルドした `eve-core` と `eve-testkit` が依存する `eve-core` が別の crate になり、型が一致せず渡せない。`eve-testkit` (Harness・偽 Port) を使うテストは統合テストとして `crates/eve-core/tests/` に置く (09 §3.4)。`src/` の中の単体テストに偽の Port が要るときは、そのテストの中に最小の実装を書く。検査は `xtask check-deps` が `crates/eve-core/src/` の中の `eve_testkit` の参照を探して行う | 型の不一致によるビルドエラーと、テストの置き場所の迷いを防ぐ |

検査方法: `xtask check-deps` (`cargo metadata` 解析。依存の規則 (R1・R2・R10 と禁止 crate 列) が見るのは normal 依存の辺だけで、dev 依存は対象外。§4.1 の「禁止 crate 列」の注) + clippy の `disallowed_methods` / `disallowed_types` (R3, R7)。詳細は 09 §7。

### 4.4 Ports (core が定義し、外側が実装する trait)

core を OS から切り離すための差し替え点 (Hexagonal / Ports & Adapters)。

**規則 (ADR-0020、確定)**

1. core は Port 以外の手段で OS に触れない。
2. **I/O を伴う Port (`FileSystem`, `ProcessRunner`, `SecretStore`) は、メインスレッドから呼ばない。** `stat` / `canonicalize` / 存在確認も I/O であり、ネットワーク FS では秒単位でブロックし得る (P3)。core はジョブ (JobSpawner) を投入し、ジョブ内で Port を呼ぶ。したがってこれらの Port は `Send + Sync` を要求する。
3. メインスレッドから呼んでよいのは非ブロッキングな Port (`Clock`、`JobSpawner`、`Paths` (起動時に解決済みの値を返すだけ。構文的な正規化 `normalize` も I/O をしない)、`FileWatcher` の登録要求、サービス Port の submit/cancel) のみ。
4. **例外**: 起動時、最初の Frame より前の設定読込は `eve-host` がメインスレッドで同期に行ってよい (UI がまだ無く、固まって見える画面がない。§9.5)。大きすぎる設定ファイルとネットワーク上の設定ディレクトリへの備え (上限 1 MiB、読込を `io` で行い 200 ms だけ待つ案) は §9.5 の手順 2 (提案、OQ-190)。
5. Port の **trait シグネチャ・型名・エラー分類の正本は本書** (§4.5 ほか)。05-platform は各 OS での実装規則 (手順・エラー写像・再試行・属性保持) を、03-core-design は core が「いつ・何を」呼ぶかの論理手順を書き、**trait を再定義しない**。シグネチャ変更が必要になったら先に本書を改訂する。
6. **trait は最初の利用者と同時に定義する** (ADR-0028)。v0.1 で定義・実装するのは `FileSystem` / `Clock` / `JobSpawner` / `Paths` のみ。下表の後の版の Port は予定であり、形はその版の着手時に確定する。
7. **OS 別の実装の版**: trait と規則は OS 共通で、v0.1 の本番実装 (eve-platform) は Windows のみ。Unix の実装 (rename + fsync、モード・所有者、シンボリックリンク・ハードリンクの `lstat` / `st_nlink`、XDG のパス、シグナル、Keychain 等) は Linux を出荷する v0.2 で入れる (macOS は 1.0 の後 (v1.x)、実機の確保が前提。確定 (ユーザー回答)、OQ-15、ADR-0045)。trait・型・エラー分類と 05 の Unix の実装規則は仕様として残し、Windows だけに通じる形に変えない (§4.7)。

| Port | 分類 | 責務 | 呼出しスレッド | 本番実装 | テスト実装 | 版 |
|---|---|---|---|---|---|---|
| `FileSystem` | I/O | 読込 (ストリーム)、原子的保存 / 直接上書き、メタデータ、正規化、退避ディレクトリの作成と走査 (v0.1)、一般のディレクトリ列挙 (v0.5)。**§4.5 が正本** | ジョブのみ | eve-platform | `MemFs` (障害注入可能) | v0.1 |
| `Clock` | 非ブロッキング | 単調時計 (`Tick`)。タイマ・Undo 結合・スワップ間隔・ジョブ進捗 | 任意 (`Send + Sync`) | eve-host (std の `Instant` から換算) | `ManualClock` | v0.1 |
| `JobSpawner` | 非ブロッキング | バックグラウンドジョブの投入 (JobId の採番、結果は `HostMsg::Job`)。ジョブ種別で `io` / `bg` (と v0.6 の `JobKind::Parse` は構文のレーン) のどれに載せるかを決める (§9.1) | メイン | eve-host (固定 2 ワーカー) | `ManualJobSpawner` | v0.1 |
| `Paths` | 非ブロッキング | `config_dir` / `state_dir` / `data_dir` / `runtime_dir` の解決結果と、入力パスの構文的な正規化 `normalize` (起動時に解決済み。ログ・スワップ・recovery・backup は `state_dir` の下、05 §7.5。作成はジョブ、ログは最初の書込時) | 任意 | eve-platform | 一時ディレクトリ | v0.1 |
| `FileWatcher` | 非ブロッキング (登録のみ) | 監視登録/解除。通知は `HostMsg::Fs`。v0.5 の M33 で形を決めた (下の「`FileWatcher` (v0.5 の M33)」。登録は要求を積むだけで、OS の呼出しは `io` のレーンの Host の作業) | メイン | eve-platform (notify) | 手動イベント注入 (`FakeWatcher`、09 §3.4) | v0.5 |
| `ProcessRunner` | I/O | 短命の外部コマンド (フィルタ・フォーマッタ)。**常にユーザー承認後のみ**。長寿命プロセス (LSP・ローカル LLM サーバの管理モード (06 §3.3.3)・プラグイン・外部エージェント) 向けの `spawn_long_lived` (`LongLivedSpec`・`terminate(grace)`) は v1.L で入れ、trait の正本は本節の下の「長寿命プロセスの API」(OS 別の実装は 05 §2.6 / §13.4 / §13.7)。承認は 07 §12 の信頼で代替 (管理モードの起動コマンドはユーザー設定のみ) | ジョブ / サービス | eve-platform | 記録のみ | v0.6 (短命。FR-709 / 710 と一緒に v0.5 から送った。08 §2.7 の M42) / v1.L (長寿命) |
| `SecretStore` | I/O | API キー等の取得/保存 | ジョブ / サービス | eve-platform (keyring) | メモリ | v1.L |
| `StdinSource` | I/O | 標準入力 (`evoeditor -`) をチャンクで読む。1 回だけ取れる。データが無い間はチャネルで待ち、取消しは `wake` で起こす (時間で区切って起きない。下の擬似コード) | ジョブのみ (`OpenStdin`) | eve-platform | 偽物 (eve-testkit) | v0.4 (M25) |
| `SystemInfo` | 非ブロッキング | 利用可能メモリ・論理コア数。巨大ファイル警告のメモリ連動用 (OQ-05: v0.1 は固定閾値で不要)、ローカル LLM サーバの管理モードでのモデルの必要メモリの確認とスレッド数の既定 (06 §3.3.3) | 任意 | eve-platform | 固定値 | v0.5 以降 (予約)。最初の利用者が v1.L になる場合はそこで定義 |

**v0.1 の Port のシグネチャ (正本)**: `FileSystem` は §4.5。残りの 3 つと、それらを束ねて `Editor::new` に渡す `Ports`、ジョブが受け取る `JobPorts`、キャンセルの `CancelToken` を次に定める。

```rust
// 擬似コード。eve-core が定義する。
struct Tick(u64);                                // 単調時刻 (ミリ秒)。起点は任意 (本番はプロセス開始、テストは 0)。
                                                 // eve-core の時刻はすべてこの型 (テスト用の時計は std の Instant を作れないので、独自の型にする)
struct Millis(u64);                              // Tick の期間 (ミリ秒)。定数 (300 ms 等) と待ち時間はこの型
impl Tick {
    fn add(self, d: Millis) -> Tick;             // `Tick + Millis`。飽和加算 (u64 の上限で止まる)
    fn saturating_sub(self, earlier: Tick) -> Millis; // self - earlier。earlier の方が後なら Millis(0) (期限切れの待ち時間を 0 にしてパニックしない)
}                                                // 比較 (Ord) も持つ。Tick 同士の加算は持たない
impl Millis { fn as_duration(self) -> std::time::Duration; } // eve-host が recv_timeout に渡すときだけ使う (eve-core は Duration を待ちに使わない)
trait Clock: Send + Sync {
    fn now(&self) -> Tick;                       // 単調時計。これ 1 本だけ (壁時計は持たない。下の「時刻の源」)
}                                                // 本番は eve-host (起動時の Instant からの経過ミリ秒)、テストは ManualClock (advance(ms))

trait JobSpawner {                               // メインスレッドからだけ呼ぶ (Send を要求しない)。メソッドは &self で、採番は内部可変性 (Cell<u64>) で行う
    fn spawn(&self, doc: Option<DocumentId>, base: Revision, kind: JobKind) -> JobId;
        // doc は対象の文書。文書に属さないジョブ (起動時の退避の走査 RecoveryScan) は None で、base は使わない (§9.3)
        // 直ちに戻る。JobId を単調増加の u64 で採番し (プロセス内で再利用しない)、JobRequest { id, doc, base, kind } を作って
        // 種別で決まる io / bg のワーカーのキューに積む (§9.1。振り分けは eve-host の JobSpawner の実装が持つ。v0.2.0 の実装は検索だけを bg に載せる。v0.6 の M36 で、種別の判定を試験の偽の `JobSpawner` と共有するために `JobKind::is_bg` に移した)。ワーカーは run_job (§9.3) を呼び、結果は HostMsg::Job(JobResult)
    fn cancel(&self, id: JobId);                 // そのジョブの CancelToken を立てるだけ (待たない)。未実行なら run_job を呼ばずに JobResult::Failed { err: JobError::Cancelled } を送る。
                                                 // 例外: OpenStdin (v0.4 の M25) は取消しが「読むのをやめて開く」意味なので、未実行でも run_job を呼び (run_job は
                                                 // 開始前の取消しでも StdinDone { end: Stopped } を返す)、StdinSource::wake で待ちを起こす (03 §9.2.2)
}                                                // 実行中なら run_job がチャンクの区切りで止めて同じ結果を返す (保存は置換・上書きを始めていれば止めずに完了する、§4.5 の「取消し」)。本番は eve-host (固定 2 ワーカー)、テストは ManualJobSpawner

// eve-host が定義する (core は知らない)。Host 自身の bg 作業 (クリップボードの文字列化、§6.3) の投入口。JobRequest ではなく、結果は core に返さない
trait HostTasks {                                // メインスレッドからだけ呼ぶ
    fn spawn_host_task(&self, task: Box<dyn FnOnce() + Send>); // bg のキューに積む (§9.1)。本番は JobSpawner と同じワーカー、テストは ManualJobSpawner が模擬する
    fn spawn_io_task(&self, task: Box<dyn FnOnce() + Send>);   // v0.5 の M33: io のキューに積む (ファイル監視の登録・解除。05 §12.2 の 9)。eve-host が eve-platform の FileWatcher の実装を作るときに、この口を渡す
}                                                // v0.2.0 の実装には無い。クリップボードの文字列化と書込は Host が使い捨てのスレッド (`eve-clip-write`) で行う (下の「v0.2.0 の実装との差」)

#[derive(Clone)]
struct CancelToken(Arc<AtomicBool>);             // 相当。cancel() で立て、is_cancelled() で読む (待たない・ブロックしない)。JobSpawner がジョブごとに作る。
                                                 // キャンセルを表す型はこれと JobError::Cancelled の 2 つだけにする (Port のエラーにキャンセルの変種を持たない)。
                                                 // 03 (構文解析の ParseRequest、v0.6)・05 (ProcessRunner、v0.6 以降)・06 (AI のプロバイダ、v1.L) もこの型を使い、別の型を作らない
                                                 // (非同期で待つ仕組みが要るなら、eve-ai の内部でこの型を包む)

trait Paths: Send + Sync {                       // 起動時に解決済みの値を返すだけ (I/O しない)。ディレクトリの存在は保証しない
    fn config_dir(&self) -> FsPath;              // EVE_CONFIG_DIR が最優先 (07 §3.1)。OS 別の既定は 05 §7.1。値 (FsPath の複製) を返す
    fn state_dir(&self) -> FsPath;               // ログ・recovery・swap・backup・inflight の親 (05 §7.5)
    fn data_dir(&self) -> FsPath;                // アプリのデータ (OS 別の既定と用途は 05 §7.1)
    fn runtime_dir(&self) -> FsPath;             // Unix のソケット等 (sidecar、v1.L-b 候補)。v0.2.0 の実装は Option にしていない。無い OS・環境の扱いは最初の利用者の版で決める
    fn normalize(&self, input: &str) -> Result<FsPath, FsError>;
        // 利用者が入力したパス (CLI 引数・file.open / file.save_as のプロンプト) を文書パスにする構文的な正規化 (05 §3.2 の手順 1〜5:
        // チルダ展開・起動時の作業ディレクトリとの結合・Windows の区切りと予約名の検査)。起動時に解決済みの値 (ホーム・作業ディレクトリ) だけを使う
        // 純粋な計算で I/O をしないので、メインスレッドから呼んでよい (core の 03 §9.2 手順 0)。canonicalize はしない (ジョブの中で行う)。
        // 失敗は InvalidPath (予約名は detail = ReservedName)。CLI の非 UTF-8 の引数は bin / eve-host が OsString のまま同じ規則で FsPath にする
}

// eve-core が定義するパスの型。std の PathBuf の newtype (非 UTF-8 のパス・Windows の不正な UTF-16 を保持する。05 §3.5)。
// Port・JobKind・FsError・DocSnapshot のパスはすべてこの型。中身を取り出す as_path() と、表示用の文字列を作る display() を持つ
struct FsPath(PathBuf);
// eve-view の境界型 (EditorEvent::DocumentSaved.path・DocumentInfo.path 等) はパスを String で運ぶ。変換は eve-core だけが行い、
// FsPath → String は表示用パス (05 §3.3 の簡略化の後。表現できない部分は U+FFFD) の一方向とする。String から FsPath へは戻さない
// (境界から入るパスは Paths::normalize を通す)。ホームの短縮 (`~/…`。ホームは Paths が起動時に解決した値、05 §3.6) もこの変換の中で行い、
// 短縮は eve-core のこの変換関数 1 つに一本化する (Frame の生成・境界型と StderrLine (§6.3) の引数はこれで作る)。Host が自分で表示用パスを
// 要るとき (§9.6 の保存の完了待ちの行) も同じ関数を呼ぶ。frontend は表示用パスを作り直さず、短縮もしない

// eve-core が定義し、Host が起動時に 1 つ作って配る共有状態 (§9.6 の置換中フラグ)。clone は同じ計数を指す
#[derive(Clone)]
struct ReplacingCount(Arc<..>);                // 中身は計数 (AtomicUsize) と置換中の表示用パスの一覧。guard(path: &str) -> Option<ReplacingGuard> (作ると +1、drop で -1。門を閉じた後は None: 置換を始めてはならない)、is_zero()、paths() -> Vec<String>、close_if_idle() -> bool (v0.6 の M36、Issue #710: 計数が 0 のときだけ、1 つの原子操作で門を閉じて true。以後どの置換も始まらない。計数が 0 でなければ何もせず false。「保存を中止して終了」の確定だけが呼ぶ、03 §9.7.1 の (c))。待ち (上限付き) は待つ側 (eve-host / bin) が is_zero() を読んで行う (wait_zero は持たない)。待つ側はブロックしない読みだけをする。paths() は終了時の stderr.quit.waiting_save の {path} に使う
                                                 // Host は 1 つを FileSystem の本番実装 (eve-platform) と MemFs の構築時に渡し、もう 1 つを
                                                 // 自分 (通常終了の待ち) と受信スレッド (非対話終了の待ち) で持つ。Port の利用者 (core) は触らない

struct Ports {                                   // Host が組み立てて Editor::new に渡す束 (§5.4)。メインスレッドの Editor が持つ
    fs: Arc<dyn FileSystem>,                     // §4.5。メインスレッドからは呼ばない (規則 2)。ジョブ側は下の JobPorts の同じ Arc を使う
    clock: Arc<dyn Clock>,
    jobs: Rc<dyn JobSpawner>,                    // 同じ実体を Host (HostTasks として) とテスト (run_jobs) がメインスレッドの中で共有する。Send でない
                                                 // (そのため Editor と Host も Send でない。外部のループからの駆動への影響は §9.2、提案、OQ-176)
    paths: Arc<dyn Paths>,
    watcher: Option<Rc<dyn FileWatcher>>,       // v0.5 の M33 の段 8 (下の「`FileWatcher`」)。None なら監視しない。jobs と同じく Rc で共有し、メインスレッドだけで使う
    // 後の版の Port (ProcessRunner v0.6 以降、SecretStore v1.L …) は最初の利用者と同時にフィールドを足す (規則 6)
}
#[derive(Clone)]
struct JobPorts {                                // ジョブ本体 run_job (§9.3) が受け取る Port。Send + Sync。JobSpawner の実装が保持してワーカーに渡す
    fs: Arc<dyn FileSystem>,
    clock: Arc<dyn Clock>,                       // 進捗の間隔 (10 Hz 以下) の判定に使う
    paths: Arc<dyn Paths>,
    stdin: Option<Arc<dyn StdinSource>>,         // v0.4 の M25: `evoeditor -` で標準入力が端末でないときだけ Host が作る (03 §9.2.2)。JobKind::OpenStdin だけが使う
    // ProcessRunner (v0.6 以降)・SecretStore (v1.L) も最初の利用者と同時に足す
}
trait StdinSource: Send + Sync {                 // v0.4 の M25。eve-platform が実装する (05 §9.1 / §9.2)。テストは偽物 (チャンクの列・遅延・エラー・閉じないパイプ)
    fn take(&self) -> Option<Box<dyn ReadChunks + Send>>; // 1 回だけ Some (2 回目は None)。端末かどうかは作る前に Host が判定する (下の注記)
    fn wake(&self);                              // 取消しのとき Host (JobSpawner) が呼ぶ。受け渡しのチャネルへ「起きよ」の印を送り、
                                                 // 待っている next_chunk を戻す (ジョブはそこで CancelToken を見る)。印は 1 つに畳む
    // 作るとき (Host): 標準入力を私有のハンドル / fd に移し、標準入力の位置には NUL / /dev/null を置く (Windows は継承しない複製を
    // DuplicateHandle で作り SetStdHandle で NUL を置いて元を閉じる。Unix は fcntl(F_DUPFD_CLOEXEC) で移して fd 0 に /dev/null を dup2)。
    // 子プロセスがパイプの読み手を持ち続けない・閉じたハンドルの値の再利用で別のものを読まないため (03 §9.2.2、05 §9.1 / §9.2)。
    // 返す ReadChunks の next_chunk は、別スレッド (eve-stdin) が読んだチャンク (最大 1 MiB) を深さ 4 のチャネルから取る。データが無い間は
    // チャネルだけで待つ (時間で区切って空のチャンクを返さない。§14 の NFR-204 の「ポーリング禁止」)。wake の印を受けたら空のチャンク
    // (Ok(Some(&[]))) を返して戻る。EOF は Ok(None)、読取の失敗は ChunkError::Io。ReadChunks を drop したら (取消し・上限・終了)、
    // eve-stdin を OS ごとの方法で起こして止め (Unix は停止の自己パイプ、Windows は CancelSynchronousIo)、eve-stdin が自分で私有の
    // ハンドル / fd を閉じて終わる (別のスレッドから閉じない。05 §9.1 / §9.2)。取消し (Stopped) のときジョブは、drop の前に
    // ReadChunks::next_ready (ブロックしない取り出し。既定は Ok(None)。M25 の (9)) で、チャネルに積まれた分 (受け渡し待ち) を取り込む
}
```

- **ジョブが Port を受け取る方法**: Host は `Ports` と同じ `Arc` から `JobPorts` を作り、`JobSpawner` の実装 (eve-host のワーカー、テストの `ManualJobSpawner`) に持たせる。ワーカーは `run_job(req, &job_ports, &cancel, emit)` (§9.3) を呼ぶだけで、`Editor` にも `Ports` にも触れない。`JobKind` は Port を持たない。I/O を伴う Port が `Send + Sync` を要求するのはこのため (規則 2)。`JobSpawner` は `JobPorts` に入れない (ジョブがジョブを投入しない。`Ports` は `JobSpawner` を含み `Send` でないので、ジョブには渡さない)。
- **JobSpawner の所有と共有**: 本番の実装 (eve-host) とテストの `ManualJobSpawner` は、どちらも `JobSpawner` と `HostTasks` を実装する 1 つの実体を `Rc` で持ち、`Ports.jobs` (`Rc<dyn JobSpawner>`) と Host (`HostTasks`)・テスト (`run_jobs()`) がメインスレッドの中で共有する。メソッドは `&self` で、JobId の採番とキューは内部可変性 (`Cell` / `RefCell`) で持つ (Editor のメソッドの中から `spawn` しても借用が衝突しない)。
- **時刻の源**: eve-core の時刻は `Clock::now()` の `Tick` だけ。Host は `step` の **先頭で 1 回** と **各メッセージを処理する直前** と **最後** に `Editor::tick(clock.now())` を呼び (§9.2)、Editor の中の「今」は最後に受けた tick の値とする (コマンドの実行中に Clock を読み直さない。Undo 結合の区切り・チョードの deadline・検索の静止の判定はすべてこの値で行う)。メッセージの処理の直前に tick するので、長いアイドルの後に届いた入力も「その入力を受けた時刻」で判定される。**テスト観点** (09 が書く): 長いアイドル (例: `ManualClock` を 10 秒進める) の後の入力が直前の Undo 単位と結合されないこと、アイドルの後に検索語を 1 文字変えたとき検索の静止 (300 ms) が即座に発火しないこと。壁時計 (UTC の日時)・pid・SID は core では使わない: manifest の `created_at`・退避ディレクトリ名 (形は 05 §7.5)・ログの時刻は eve-host / eve-platform が std で取る。ジョブ (core の `run_job`) が退避ディレクトリを要るとき (「退避先に保存」) も、名前・`created_at`・代替の退避先 (SID) は `FileSystem::write_recovery` (§4.5) の実装が決め、`JobPorts` に壁時計・pid は足さない。テストでのこれらの値の源は 1 つで、09 §3.4 の `MemFs` の行 (時刻は Harness の now、pid と SID は固定値) が定める。
- テスト実装 (`eve-testkit`) は同じ trait を実装する: `MemFs` (障害注入)、`ManualClock` (`advance(ms)` で進める `Tick`)、`ManualJobSpawner`、一時ディレクトリの `Paths`。
- **`ManualJobSpawner`** (テストのジョブ実行の唯一の実装): `spawn` はジョブをキューに積むだけで実行しない。テストが `run_jobs()` を呼ぶと、キューのジョブを積まれた順に **同じスレッドで** `run_job` で実行し、`emit` された結果を順に Host の受信口 (inbox) に積む (ジョブの実行中に生まれた結果も同じ順に積む)。`run_jobs()` は Editor のメソッドの外 (Host の step の間) で呼ぶので、Editor を借用中に結果が再入することは起きない。積まれた結果は次の `Host::step` で処理される。`cancel` は本番と同じ意味 (未実行ならキューから外して `Cancelled` を積む)。ただし `OpenStdin` (v0.4 の M25) はキューから外さずに残して `CancelToken` を立て、`JobPorts.stdin` の `wake` を呼ぶ (`run_jobs()` で実行し、`StdinDone { end: Stopped }` を積む。本番と同じく、標準入力の取消しは「読むのをやめて開く」意味で、終端は常に `StdinDone`)。`HostTasks::spawn_host_task` も同じキューに積み、`run_jobs()` で同じスレッドで実行する (クリップボードの文字列化の模擬)。
  - **`run_jobs_stale()`**: Revision の不一致を意図的に作る (09 §3.4)。キューのジョブを実行する前に、ハーネスが対象の文書を 1 回編集して (Revision を進めて) から `run_jobs()` と同じ手順で実行する。つまり「`run_jobs()` の前に編集を入れる」ことの短縮形で、ジョブの `base` は編集前の Revision のまま残る。編集はハーネスが Editor の外 (step の間) で入れる。
- **`ThreadGuard`** (メインスレッドでの I/O の検出、規則 2 / ADR-0020 の自動検査。`ManualJobSpawner` とは別の機構): debug ビルドと feature `test-hooks` で有効。**印 (スレッドローカル) とその検査関数は eve-core に置く** (eve-platform は eve-host を知らないため)。Host は Editor のメソッドを呼んでいる間だけ eve-core の関数で印を立て (RAII のガード)、`MemFs` と本番の Port (eve-platform) の各メソッドの入口は eve-core の関数 `assert_not_main_thread_fs()` を呼び、印が立っていれば panic する (どちらでもないビルドでは空の関数)。`ManualJobSpawner` の `run_jobs()` は印の外で走るので誤検出しない。同じ印で、メインスレッドでの 64 KiB 超の `String` の生成 (クリップボードの文字列化、MR5) とワーカーと共有する `Mutex` の取得 (MR9) も `debug_assert` で検出する。

**v0.2.0 の実装との差** (2026-11-05 に突き合わせた。名前と形の差は上の擬似コードを実装に合わせた。ここに残すのは、仕様の意図を残して実装を後で合わせるもの (直す版を書く) と、まだ実装の無いもの):

| 仕様 | v0.2.0 の実装 | 扱い |
|---|---|---|
| `HostTasks::spawn_host_task` (クリップボードの文字列化を bg のキューで行う。§4.3 R11 の「作業スレッドは固定 2 本」) | 無い。Host がクリップボードの文字列化と書込を使い捨てのスレッド `eve-clip-write` で行う (取得の `eve-clip-read` は §9.1 の表のとおり) | R11 との食い違い。v0.3 の M16 (Host の整理、STR-C3) で、bg に寄せるか R11 の例外として書くかを決める |
| `JobSpawner` が種別で `io` / `bg` を選ぶ (`kind.lane()`) | `JobKind` に lane を持たない。`JobKind::is_bg` (v0.6 の M36 までは eve-host の `ThreadJobSpawner::is_bg`) が `Search` だけを bg に載せ、ほかはすべて io (v0.4 の M24 で `FindNext` と `ReplaceAll` も bg に載せる。03 §12.3.1 の「最悪の入力の上限」) | 割当の差は §9.1 の「v0.2.0 の実装との差」 |
| `ThreadGuard` / `assert_not_main_thread_fs()` (メインスレッドでの I/O の自動検査) | 無い | 未実装。v0.3 の M13 (安全網) で入れるかを決める |
| `HostTasks::spawn_io_task` (v0.5 の M33) | M33 の段 7 で入れた。eve-host の `HostTasks` は `spawn_io_task` だけを持ち、`ThreadJobSpawner` が実装する (`io` のキューにジョブと同じ順で積む。作業のパニックはその作業だけを捨ててレーンを続ける。キューが閉じていれば作業を走らせずに手放す) | `spawn_host_task` (bg の口のクリップボードの文字列化) は上の行の扱いのまま持たない。`ManualJobSpawner` は `HostTasks` を模擬しない (core の試験の監視は `FakeWatcher` で、io の作業を使わない。要るようになったら足す) |
| `ManualJobSpawner::run_jobs_stale()` | 無い。`new`・`pending`・`run_jobs`・`cancel_all`・`take_results` を持つ。`spawn_host_task` の模擬も無い | Revision の不一致は、テストが `run_jobs()` の前に編集を入れて作る。`run_jobs_stale` は要るときに足す |

**長寿命プロセスの API (`ProcessRunner::spawn_long_lived`、v1.L。trait の正本は本節)**: LSP サーバ (v1.L-a)、ローカル LLM サーバの管理モード (v1.L-b、06 §3.3.3)、外部エージェント (v1.X) が使う。短命の `spawn` の形は、それを使う FR-709 / 710 を入れる版 (v0.6 の M42。v0.5 から送った、08 §2.7) の着手時に本節で確定する (05 §2.6 の案)。各 OS での実装 (Job Object / プロセスグループ、優先度、プロセス木の終了、ログの上限) は 05 §2.6 / §13.4 / §13.7 が定め、本節の型を再定義しない。フィールドの細部は v1.L 着手時に本節で確定する (規則 6)。

```rust
// 擬似コード。eve-core が定義し eve-platform が実装する。ジョブ / サービスのスレッドから呼ぶ (規則 2)
struct LongLivedSpec {
    argv: Vec<OsString>, cwd: Option<FsPath>, env: Vec<(OsString, Option<OsString>)>, // None = 削除
    stdio: LongLivedStdio,           // Piped (LSP: stdin/stdout をプロトコルに使う) | LogOnly (llama-server: 標準出力・標準エラーは上限付きのログとしてだけ読む)
    log_ring_bytes: usize,           // LogOnly のときの保持上限 (既定 64 KiB。管理モードは 256 KiB、06 §3.3.3。MR8)
    priority: ProcessPriority,       // Normal | BelowNormal (推論サーバの既定)
    kill_tree_on_exit: bool,         // 既定 true (エディタの終了・異常終了で子孫を残さない)
}
trait ProcessRunner: Send + Sync {
    // 承認は 07 §12 の信頼 (ワークスペース層) またはユーザー層の起動コマンドの確認で代替する。
    // 終了・クラッシュは HostMsg::Service(ProcessExited { id, status }) で通知する
    fn spawn_long_lived(&self, spec: LongLivedSpec) -> Result<ProcessHandle, ProcessError>;
}
// ProcessHandle: id / pid、stdin / stdout のパイプ (Piped のとき)、ログのリング、terminate(grace: Duration) (終了要求 → 猶予 → 強制終了)
```

**`FileWatcher` (v0.5 の M33。trait の正本は本節)**: ファイル監視 (FR-117、03 §9.5.1) と設定の自動の再読込 (FR-706、07 §6) が使う。OS ごとの実装 (notify・監視できる FS・イベントの選り分け) は 05 §12.2。v0.4 までの 05 §2.5 の案 (`watch` が結果を同期に返す・`WatchKind` / `WatchCaps`・イベントの種類の区別) は採らない (M33 の仕様の PR で改めた。理由は 07 §12.6.3 の「登録の呼び出し」)。

```rust
// 擬似コード。eve-core が定義し eve-platform が実装する。メインスレッドから呼ぶ (規則 3。どのメソッドも要求を積むだけで OS を呼ばない)
trait FileWatcher {
    fn watch_dir(&self, dir: &FsPath) -> WatchId;      // ディレクトリを非再帰で監視する要求。WatchId は呼び出し側が数え上げに使う (同じ dir を 2 回頼まない。数え上げは core)。
                                                      // 実際の登録 (監視できる FS の判定と notify の watch) は io のレーンの Host の作業で行い、結果を
                                                      // HostMsg::Fs(FsEvent { watch, kind: Started | Failed { err } }) で返す
    fn unwatch(&self, id: WatchId);                   // 監視を外す要求 (結果は送らない。外した後に届いたイベントは core が捨てる)
}
struct FsEvent { watch: WatchId, kind: FsEventKind }
#[non_exhaustive] enum FsEventKind {
    Started,                        // 登録できた
    Failed { err: WatchError },     // 登録できなかった (この WatchId は監視していない)
    Changed { name: OsString },     // dir の直下の name のファイルに何か起きた (作成・変更・削除・改名の元と先。種類は区別しない。読むだけの開閉は含めない)
    Rescan,                         // 取りこぼしの恐れ (イベントのあふれ・監視の誤り)。dir の全文書を照合する
    Lost,                           // 監視が失効した (監視中のディレクトリそのものの削除・改名・監視の読取の失敗。05 §12.2 の 10)。dir の全文書を照合し、次の確かめで張り直す
}
#[non_exhaustive] enum WatchError {
    Unsupported { fs: String },     // 監視しない FS (05 §12.2 の 4。fs は FS の名前: "network"・"9p" など。診断と知らせに使う)
    Limit,                          // OS の上限 (inotify の max_user_watches など)
    Denied, NotFound, Other,
}
// 本番は eve-platform (watcher はプロセスに 1 つ。05 §12.2 の 5)、テストは FakeWatcher (要求を記録し、試験が FsEvent を入れる。09 §3.4)。
// crate の向き: eve-platform は eve-host に依存しない。eve-host は eve-platform の実装を作るときに 2 つのクロージャを渡す:
//   io の口 `Box<dyn Fn(Box<dyn FnOnce() + Send>)>` (HostTasks::spawn_io_task を包んだもの。登録・解除を io のレーンで行う) と、
//   知らせの口 `Arc<dyn Fn(FsEvent) + Send + Sync>` (受信口へ HostMsg::Fs を送る。notify のコールバックと io の作業から呼ぶ)
// Ports に `watcher: Option<Rc<dyn FileWatcher>>` を足した (M33 の段 8。規則 6。None なら監視しない: 監視を使わない試験とヘッドレス)。
// JobSpawner と同じく、メソッドは &self で採番は内部可変性 (Rc<dyn …> で共有し、Ports の Clone と両立する)
```

- **実装の状態 (M33 の段 7、07 §12.6.2)**: trait と型 (`eve_core::{FileWatcher, WatchId, FsEvent, FsEventKind, WatchError}`。`WatchError` は `Display` と `Error` を持つ)、本番の `eve_platform::watch::NotifyWatcher` (`NotifyWatcher::new(io, sink)`。上の 2 つの口の型は `IoSpawn` / `FsSink`)、組み立ての `eve_host::file_watcher(tasks: &Rc<dyn HostTasks>, tx)` (`tasks` は弱い参照で持ち、監視が `io` のワーカーの寿命を延ばさない。`tasks` が無い・`io` のキューが閉じた後の要求は走らせずに捨てる)、`HostMsg::Fs(FsEvent)` (Host の `step` は段 8 まで捨てる)、偽物の `eve_testkit::FakeWatcher` を入れた。**知らせの順の約束** (`eve_core::FileWatcher::watch_dir` の説明が正本): `Started` / `Failed` は要求ごとに 1 回 (登録の作業のパニックも `Failed { Other }`)。`Started` より先に同じ識別の `Changed`・`Rescan`・`Lost` が届き得る (登録の直後の変更。05 §12.2 の 9 の (a)) ので、core は結果を待っている識別の知らせも受ける。`Failed` より先に `Changed` などが届き得るが、`Failed` を受けたらその識別の前の知らせは捨ててよく、`Failed` の後に届いた同じ識別の知らせも捨てる (監視していない)。`Started` の後の `Lost` はその監視の失効 (登録の直後に消えたときは `Started` の後にもう一度 `Lost` が届く)。終了の後 (`io` のキューが閉じた後) の要求には結果が届かない。
- **実装の状態 (M33 の段 8、07 §12.6.2)**: `Ports.watcher: Option<Rc<dyn FileWatcher>>` と `Editor::on_fs_event` を足した (規則 6。core の監視の張り外し・待ち合わせ・照合が最初の利用者、03 §9.5.1)。持たせ方は `JobSpawner` に揃え、trait のメソッドを `&self` に改めた (段 7 の `&mut self` から。eve-platform の `NotifyWatcher` は識別の採番を `Cell` で、`FakeWatcher` は `RefCell` で持つ)。`eve_host::file_watcher` は `Rc<dyn FileWatcher>` を返し、bin が `Ports.watcher` に入れる。Host の `step` は `HostMsg::Fs` を `Editor::on_fs_event` へ渡す。決めた点と退けた案 (`Rc<RefCell<dyn FileWatcher>>` で包む・`Editor` が取り出して持つ) は 07 §12.6.3。

**サービス Port** (長寿命の非同期サービス。v0.6 以降)

| Port | 責務 | API の形 | 版 |
|---|---|---|---|
| `SyntaxProvider` | 解析・ハイライト | **独立したサービスにしない** (2026-12-03、ADR-0015): `JobKind::Parse` のジョブの中で呼ぶ trait で、自分のスレッド・キュー・取消しを持たない。結果は `HostMsg::Job`。形の正本は [03 §16.3](03-core-design.md#163-syntaxprovider-trait) | v0.6 |
| `LanguageService` | 補完・診断・定義・ホバー・フォーマット | submit / cancel / shutdown の **同期 API** (内部でキューに積むだけ)。結果は `HostMsg::Service` | v1.L |
| `AiService` | AI 要求 (指示編集・補完・チャット)。送信内容は core が確定済みのものだけを受け取る。ローカル LLM の能力 (`LlmCaps`) と状態 (読込中・準備完了・停止) を `HostMsg::Service` で通知する (06 §4.2) | 同上。ストリーミング断片は `HostMsg::Service` で逐次 | v1.L |

**Port にしないもの**: クリップボードは Port ではなく Effect 経路 (§6.3、ADR-0021)。ブロックし得る取得 (X11/Wayland で数百 ms) を同期 Port にすると P3 に反し、OSC 52 は端末出力ストリームを持つ eve-tui にしか実行できないため。

### 4.5 FileSystem Port (正本)

本節を `FileSystem` Port の唯一の正本とする。名前は 05 の系統に揃える。「所有者のみの書込」(`SaveOptions.private`) と「外部変更の比較キー」(`FileStamp`) を含む。

```rust
// 擬似コード。eve-core が定義し eve-platform が実装する。全メソッドはジョブ内からのみ呼ぶ。
trait FileSystem: Send + Sync {
    fn metadata(&self, path: &FsPath) -> Result<FileMeta, FsError>;          // stat 相当 (シンボリックリンクは辿る。リンク自体の情報は FileMeta.link)。
                                                                             // パスが無いとき、親フォルダも無ければ NotFound + ParentMissing { dir }、親があれば NotFound (detail なし)
    fn canonicalize(&self, path: &FsPath) -> Result<FsPath, FsError>;
    fn list_dir_names(&self, dir: &FsPath) -> Result<Vec<String>, FsError>; // v0.4 (M26): ディレクトリの項目の名前 (UTF-8 で表せるものだけ、並びは問わない)。`config.reload` が `locales/` を一覧する (07 §17.4。中身は読まない)。既定は Unsupported
    fn open_read(&self, path: &FsPath) -> Result<Box<dyn ReadChunks + Send>, FsError>; // チャンク読込 (既定 1 MiB)。キャンセルはジョブが next_chunk の間で CancelToken を見る (§4.4)。
                                                                             // NotFound の区別は metadata と同じ (親フォルダが無ければ ParentMissing)
    fn write_atomic(&self, path: &FsPath, data: &mut dyn ReadChunks, opts: &SaveOptions) -> Result<SaveReport, FsError>; // data の失敗 (ChunkError) で書込を止め、一時ファイルを消して SourceFailed を返す。ただし ChunkError::Io(e) (読込側の変種。core のエンコーダは返さない) を受けたときは中の e をそのまま返す (v0.3 の M16 で実装に合わせて明記)
        // 取消し: data (core のエンコーダ) が一時ファイルへの書込の間に CancelToken を見て ChunkError::Aborted を返せる。
        // ReplaceFileW (新規ファイルは MoveFileExW、Unix は rename) の呼出しを始めた後は取消しを見ず、完了まで進めて結果 (Saved になる SaveReport、または失敗) を返す (下表「取消し」)
    fn write_in_place(&self, path: &FsPath, data: &mut dyn ReadChunks, len: u64, opts: &SaveOptions, cancel: &CancelToken) -> Result<SaveReport, FsError>;
        // 直接上書き (ADR-0016)。呼ぶ前に core が同じ Snapshot について **乾式走査** (エンコード + 照合。書込なし) を終え、
        // 表現不能が無いことと出力のバイト長 len を確定していること (下表「直接上書き」)。data は乾式走査と同じエンコードをもう一度流す。
        // 取消し: cancel はジョブの CancelToken。Port は上書きの開始 (05 §4.4 手順 6) より前の段 (照合・開く・事前バックアップの書込のチャンクごと) でだけ見て、
        // 立っていれば一時名のバックアップとフラグを消して SourceFailed を返す (元ファイルは無傷。run_job が JobError::Cancelled に写す)。
        // 手順 6 以降は見ず、data も ChunkError::Aborted を返さない (下表「取消し」)
    // create_dir_all_private は trait に置かない (v0.2.0 の実装)。所有者のみのディレクトリの作成は、recovery・swap・state を書く各メソッドの実装 (eve-platform) の内部で行う
    fn remove_file(&self, path: &FsPath) -> Result<(), FsError>;             // recovery/swap の後始末
    fn inflight_for(&self, path: &FsPath) -> Result<Vec<InflightRecord>, FsError>; // v0.1: 1 パス分の保存中フラグ (recovery/inflight/<hash(path)>/ の中の <pid>-<seq>.toml。保存ジョブごとに 1 件、<seq> はプロセス内の通し番号、05 §7.5) だけを読む。
                                                                             // 開くジョブが **開くたびに 1 回** 呼ぶ (存在するファイルでも NotFound でも。03 §9.2)。キーは開くパスと、
                                                                             // シンボリックリンクならリンク先の 2 つまで (同じなら 1 つ。キーの作り方は下表「保存中フラグのキー」)。ディレクトリを列挙しないので O(1)
                                                                             // (読むのは高々 2 つの小さなディレクトリ)。フラグのディレクトリが無ければ空の Vec。書いた他のプロセスが動いていて、
                                                                             // 痕跡が確かに無い Atomic / NewFile の記録は含めない (v0.6、05 §4.6)
    fn write_recovery(&self, doc: &DocSnapshot) -> Result<FsPath, FsError>; // v0.1: 「退避先に保存」(JobKind::WriteRecovery)。実装が出力先を新しく作り、緊急退避と同じ形式で書いて、書いたディレクトリを返す:
                                                                             // state_dir/recovery/rescue/<UTC timestamp>-<pid>[-<n>]/ を所有者のみで作り (名前の形の定義は 05 §7.5 の「退避ディレクトリの名前の形」)、
                                                                             // 本文 (<n>-<basename>.txt) と manifest.toml (reason = "user_save"、created_at) を書く。state_dir を使えなければ代替の退避先
                                                                             // (§11.2.1、05 §7.5。Windows は %TEMP%\eve-recovery-<SID>\rescue\) の下に同じ名前で作る。壁時計・pid・SID は実装 (eve-platform) が取る
                                                                             // (core は取らない、§4.4「時刻の源」)。全部書けなければ FsError (部分的に書いた分は manifest に written = false で残る)
    fn list_recovery_dirs(&self) -> Result<Vec<RecoveryDirEntry>, FsError>;  // v0.1: 起動時の退避の案内 (msg.recovery.found / found_rescue、§9.3) 用。state_dir/recovery/ 直下と recovery/rescue/ 直下、
                                                                             // 代替の退避先の同じ位置にある、05 §7.5 の名前の形 (<UTC timestamp>-<pid>[-<n>]) に合うディレクトリだけを返す (inflight/ は見ない。
                                                                             // 形に合わない名前は無視。中のファイルは読まない。05 §7.5 の「recovery/ の走査と削除の規則」)。場所が無ければ空の Vec
    fn list_inflight(&self) -> Result<Vec<InflightRecord>, FsError>;         // v0.2: 保存中フラグ (recovery/inflight/) の一覧 = 置換途中のクラッシュ痕跡。書いたプロセスが動いているもの (自分を含む) は除く。
                                                                             // 解析できないフラグは malformed = true (target は空) で返す。状態ディレクトリが無ければ空。在るのに列挙できなければ Err (走査は何も片付けない、05 §4.6)
    fn rename_no_replace(&self, from: &FsPath, to: &FsPath) -> Result<(), FsError>; // v0.2: from を to の名前に変える。to が在れば失敗する (置き換えない)。同じボリュームだけ。M6e の「退避名を元の名前に戻す」(05 §4.6)。
                                                                             // Unix の退路 (link + unlink) で link の後に from を消せなかったときは Err を返す。to は作られ、from も残る (呼び側は to の有無で確かめる。SAF-40)
    fn list_orphan_backups(&self) -> Result<Vec<OrphanBackup>, FsError>;     // v0.2: state_dir/backup/ 直下の in-place の事前バックアップ (*.bak / *.bak.tmp、05 §7.5)。名前の pid が動いているもの・サブディレクトリ・
                                                                             // 形に合わない名前は含めない。.bak.tmp は、読めないフラグ・その写しを記録したフラグが同じキーにあれば含めない (v0.6、05 §4.6)。.bak はどのフラグが記録したかを見ない (照合は core)。OrphanBackup { path, pid, partial (.bak.tmp か), len }
    // ── スワップ (v0.2、FR-118、03 §10.2。置き場所と形式は 05 §7.5。実装が置き場所を決める) ──
    fn write_swap(&self, doc: &DocSnapshot) -> Result<(), FsError>;          // 文書のスワップを書く (所有者のみ)。実装していない Port は Unsupported で、core はそのセッションのスワップを止める
    fn discard_swap(&self, doc: DocumentId, path: Option<&FsPath>) -> Result<(), FsError>; // その文書のスワップを消す (保存成功で clean・正常終了など、03 §10.2)
    fn list_swaps(&self) -> Result<Vec<SwapEntry>, FsError>;                // 起動時の復旧の提案用 (RecoveryScan)
    fn read_swap(&self, entry: &SwapEntry) -> Result<SwapBody, FsError>;     // 復旧の適用
    fn remove_swap(&self, entry: &SwapEntry) -> Result<(), FsError>;         // 復旧の破棄
    // ── 状態ファイル (v0.2。state_dir の下の evoeditor 自身の小さなファイル。例: last_version.toml、05 §7.1) ──
    fn read_state_file(&self, name: &str) -> Result<Vec<u8>, FsError>;
    fn write_state_file(&self, name: &str, data: &[u8]) -> Result<(), FsError>; // 原子的に書く (所有者のみ)
    fn set_aside_state_file(&self, name: &str) -> Result<(), FsError>;      // 読めない状態ファイルを別名に退ける (消さない)
    fn read_dir(&self, dir: &FsPath, max_entries: usize) -> Result<DirListing, FsError>; // v0.5 の M31 (ワークスペースの走査。ファインダ・横断検索、03 §12.7.2。パスの補完は送った)。
                                                                             // dir の直下の項目を max_entries 個まで返す (`.` と `..` は返さない。並びは問わない。追加の stat をしない)。
                                                                             // dir が無い → NotFound (detail なし。dir がダングリングのリンクなら DanglingLink)、ディレクトリでない (ファイルを指すリンクを含む) → InvalidPath (detail なし)、読めない → PermissionDenied。既定は Unsupported
    fn read_checked(&self, dir: &FsPath, name: &OsStr, max_len: u64, safe_dirs: &[FsPath], links: DirLinks) -> Result<CheckedRead, FsError>; // v0.5 の M33 (ワークスペース設定と .editorconfig、07 §12.1 の OWN-1〜OWN-7)。
                                                                             // 形は PO の決定 2026-11-23 の A で改めた (11-22 の (6) の `check: OwnerCheck` をやめた。07 §12.6.3)。
                                                                             // 順: dir を開いて固定する (links = NoFollowFromEve なら、dir の中の最後の `.eve` (WORKSPACE_CONFIG_DIR。全 OS で大文字小文字を区別しない) の要素から
                                                                             // dir までを 1 つずつリンクを辿らずに開く。`.eve/themes` の `.eve` も辿らない) → name の有無を開かずに確かめる (無ければ dir の判定に依らず Ok(Missing)) →
                                                                             // 開いた dir の最終のパス (Windows は GetFinalPathNameByHandleW、Linux は /proc/self/fd/N の readlink) が safe_dirs (workspace.safe_directories。
                                                                             // canonicalize した形) のどれかか、その下なら所有者の判定を省く (OWN-5。ふつうのファイルかとリンクを辿らないことは確かめる)。下でなければ dir を判定する →
                                                                             // dir の中の name を開いて判定し、同じハンドルから max_len + 1 バイトまで読む (判定と読込の間に差し替えられない)。
                                                                             // dir が無い・ディレクトリでない・name が無い → Ok(Missing)。dir が読めない → PermissionDenied。共有違反 (Windows)・リース (Linux) → Busy (一時の失敗)。
                                                                             // name が 1 つの名前でない (空・`.`・`..`・区切り)・dir に `..` がある・NoFollowFromEve で dir に `.eve` が無い・Windows で dir か name の要素の
                                                                             // 末尾が `.` か空白か要素に `:` がある (Win32 の正規化で `.eve.` が `.eve` を開く) → InvalidPath。既定は Unsupported (core は「読まない」として診断する)
}
const WORKSPACE_CONFIG_DIR: &str = ".eve";                                  // v0.5 の M33。ルートの目印と read_checked のリンクを辿らない要素で共有する
enum DirLinks { Follow /*.editorconfig の置き場所*/, NoFollowFromEve /*.eve・.eve/themes*/ } // v0.5 の M33 (PO の決定 2026-11-23 の A)
enum CheckedRead {                                                           // v0.5 の M33
    Missing,                                                                 // ファイルが無い (判定していない)
    Read { bytes: Vec<u8> },                                                 // 判定を通って読んだ (max_len 以下)
    TooLarge,                                                                // max_len を超えた (読んだ分は捨てる)
    Rejected { what: CheckedObject /*Dir | File*/, verdict: OwnerVerdict },  // 判定で読まなかった
}
enum OwnerVerdict {                                                          // 07 §12.1 の OWN-2 / OWN-3 / OWN-7 の診断の材料
    NotOwner { owner: String /*アカウントの名前。名前に直せなければ SID・uid の文字列*/ },
    OthersCanWrite { who: Vec<String> /*書込を許されたアカウントの名前 (Windows。NULL の DACL は "Everyone"、読めない型の ACE は "ACE type 0x.."。M33 の段 4)。
                                        Unix は o+w なら "others"、拡張 ACL があれば "acl"*/ },
    Unknown { fs: String /*"exFAT"・"FAT32"・"9p" など。Windows の遠くのボリューム (SMB など) は "remote"。問い合わせの失敗と、開いた物が判定した場所と違うとき
                           (07 §12.1 の OWN-6) は "query_failed"。Linux 以外の Unix は "unsupported" (所有者を写す FS と拡張 ACL を見分けていない)*/ },
    NotRegular,                                                              // ふつうのファイルでない (ディレクトリ・FIFO・デバイス・シンボリックリンク・ジャンクション・名前の代理の再解析点・許可リストに無い再解析点)
}
}
struct DirListing { entries: Vec<DirEntry>, truncated: bool /*max_entries 個を返した後にまだ項目があったので列挙をやめた*/, incomplete: bool /*列挙そのものが途中で失敗した (SMB の切断・NFS の ESTALE など)。そこまでの項目を返す。項目 1 つの読み取りの失敗はその項目を飛ばすだけで立てない*/ }   // v0.5 の M31
struct DirEntry  { name: OsString /*最後の要素だけ。UTF-8 で表せない名前もそのまま*/, kind: EntryKind,
                   len: Option<u64> /*列挙で追加の I/O なしに分かるときだけ (Windows の FindNextFileW の File)。Unix とファイル以外は None*/,
                   offline: bool /*読むと呼び戻しが起きる項目 (Windows の RECALL_ON_DATA_ACCESS / RECALL_ON_OPEN / OFFLINE の属性。OneDrive のオンライン専用など)。種類を問わず (ディレクトリ・リンクでも) 属性があれば立つ (どう扱うかは呼ぶ側、03 §12.7.2)。Unix は false*/ }
enum EntryKind   { File, Dir, Symlink /*シンボリックリンク・ジャンクション・名前の代理の再解析点。辿らない*/, Other /*FIFO・ソケット・デバイス*/ }
// 種類は列挙が返すもの (Windows の属性、Unix の d_type) から決める。FS が種類を返さない (d_type が DT_UNKNOWN) ときだけ実装が lstat で補う (05 §2.1)
// 既定の実装: v0.2.0 の実装では metadata / canonicalize / open_read / write_atomic 以外のメソッドが既定の実装 (空の一覧・Unsupported・Other) を持つ。
// 一覧を返すメソッドの既定は Ok(空) (例外: v0.5 の read_dir の既定は Err(Unsupported)。空のディレクトリと区別するため)、書くメソッドの既定は Err (Unsupported または Other)。テストの MemFs が上書きを忘れても黙るので、
// MemFs と実 FS に同じ試験を掛ける契約試験を v0.3 の M16 で足す (docs/review/v0.3-findings.md の STR-D3)

struct FileMeta  { kind: FileKind /*File|Dir|Other*/, len: u64, mtime: FileTime, readonly: bool,
                   file_id: Option<FileId>, nlink: u32, link: Option<LinkInfo /*dangling 含む*/>, fs_kind: FsKind /*Local|Network|Unknown*/,
                   owner_is_me: Option<bool> /*他ユーザー所有の事前判定 (05 §4.4)。判定できない OS・FS は None*/,
                   file_id_unique: bool /*v0.5 の M31: file_id を「同じファイルか」の判定に使ってよい (Windows の NTFS / ReFS のローカルのボリュームで 0 でない値、Unix の Local)。
                                          FAT・exFAT・Network・Unknown は false (値が使い回され・重なり得る)。03 §12.7.6、05 §5.4*/,
                   offline: bool /*v0.5 の M33 の段 8: 中身を読むと呼び戻しが起きる (Windows の FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS。OneDrive のオンライン専用など)。
                                   監視の照合 (MetaPurpose::WatchCheck) はこのファイルの内容ハッシュを取らない (03 §9.5.1 の WATCH-5)。Unix は常に false*/ }
struct FileStamp { mtime: FileTime, len: u64, file_id: Option<FileId>, hash: Option<ContentHash> } // 外部変更の比較キー (計算規則は 05 §5.5)
struct RecoveryDirEntry { path: FsPath, rescue: bool /*true = 「退避先に保存」の退避 (rescue/ の中)。false = 異常終了の退避 (recovery/ 直下)*/ } // 代替の退避先 (05 §7.5) かどうかは持たない (v0.2.0)
// write_recovery / list_recovery_dirs の場所 (state_dir と代替の退避先) は、FileSystem の実装が構築時に Host から受け取る
// (本番は eve-platform が Paths と同じ解決結果を持つ。MemFs はテストの Paths の一時ディレクトリ)
// 提案、OQ-200 (採る場合に加える): 退避・事前バックアップの件数と合計容量の上限の確認 (05 §7.5) は、list_recovery_dirs が中のファイルを
// 読まず大きさも返さないので、上の操作だけではできない。採る場合は FileSystem に
//   fn list_backup_stats(&self) -> Result<StorageStats, FsError>;  // v0.1: recovery/ (rescue/ を含む) と backup/ 直下の件数と合計バイト数だけを返す (中身は読まない)
// を加え、RecoveryScan のジョブがこれも呼び、RecoveryFound に stats: Option<StorageStats> (取れなければ None) を加える。
// struct StorageStats { recovery_count: u32, recovery_bytes: u64, backup_count: u32, backup_bytes: u64 }。上限との比較と案内は core が行う
struct FileTime { secs: i64, nanos: u32 }   // ファイルの更新時刻 (UNIX 紀元からの経過。OS の値をそのまま写す)。等しいかどうかの比較にだけ使い、
                                            // 時計としては使わない (Clock とは無関係。表示もしない)。FS が持たない精度は 0
struct ContentHash([u8; 8]);                // 内容ハッシュ (XXH3-64、64 ビット)。16 MiB 以下のファイルだけ、読込ジョブ・保存ジョブの中で計算する。算出の範囲と手順は 05 §5.5 (§13.7)
trait ReadChunks { fn next_chunk(&mut self) -> Result<Option<&[u8]>, ChunkError>; } // 読込では Port が、保存では core のエンコーダが供給する
enum ChunkError {
    Io(FsError)  /*読込側: 読込の途中の I/O 失敗。kind の写像は open_read と同じ (05 §4。例: 共有違反 → Busy、到達不能 → Other + Network、
                   読込中の削除・切り詰め → Other)。開くジョブは JobError::Fs(その FsError) で Failed を返し、文書は開かない (03 §9.2)*/,
    Unmappable   /*保存側: エンコード・照合で表現不能 (黙示置換を含む) を検出したので書込を打ち切る。位置は core が走査を続けて集める (03 §9.3 手順 5b)*/,
    Aborted      /*保存側: **置換の前の段で CancelToken により中断した** ことだけを表す (write_atomic の一時ファイルへの書込の間に CancelToken が立っていた)。
                   run_job が JobError::Cancelled に写す。Port は一時ファイルを消して SourceFailed を返す。
                   write_in_place の data (本書込のエンコーダ) は、03 §9.3 手順 5d で Atomic から切り替わった場合も含めて Aborted を返さない
                   (直接上書きで取消しを見るのは乾式走査の段 (05 §4.4 手順 0) と Port の事前バックアップまでの段だけ。下表「取消し」)*/,
    OutOfMemory { requested: u64 } /*保存側: エンコーダのバッファの try_reserve が失敗した (§11.2.2)。run_job が JobError::OutOfMemory に写す。
                   Port の扱いは Unmappable と同じ (write_atomic は一時ファイルを消して SourceFailed。write_in_place の本書込で返ったら InPlaceFailed { backup }。
                   乾式走査と同じ確保なので、本書込で起きるのは乾式走査の後に空きメモリが減った場合だけ)*/,
}
enum Expect { Absent /*新規作成: 存在しないことを期待*/, Stamp(FileStamp) /*書き始める前と置換の直前の 2 回照合*/,
              Any /*照合しない。利用者のファイルの保存では使わない (上書きを確認した後も、確認の時点の Stamp(current)、削除されていれば Absent を使う、03 §9.3)。
                    evoeditor 自身だけが書く状態ファイル (スワップ等、v0.2、05 §4.1) のための値で、v0.1 では未使用*/ }
struct SaveOptions {
    expected: Expect,              // 書き始める前と置換の直前の 2 回照合。不一致なら FsErrorKind::Conflict (FR-117)
    in_place_backup: InPlaceBackup, // Required (既定) | SkipConfirmed (利用者が「バックアップなしで上書き」を承認した再投入のときだけ)。write_in_place にのみ効く (下の enum、03 §9.3)
    fsync: FsyncLevel,             // 既定値は 07 §5 (OQ-77)
    private: bool,                 // 新しく作るファイル (一時ファイル・最終ファイル) を所有者のみ (Unix 0600 / Windows 所有者のみ DACL) で作る。意味はこれだけで、
                                   // 保存中フラグ・照合の有無には関わらない (05 §2.1)。swap・backup・inflight・退避先に保存は true (NFR-505)。緊急退避は Port を使わない (§11.2.1)
    state_file: bool,              // true = evoeditor 自身の状態ファイル (スワップ・manifest 等) の書込で、保存中フラグを書かない (05 §4.1 手順 0d・7・8)。
                                   // 利用者のファイルの保存では常に false。照合を省くかは expected だけで決まる (Expect::Any のときだけ省く。05 §2.1 / §4.1)
    preserve: PreserveAttrs,       // 置換で保つ属性の方針 (OS 別の手順は 05 §4)。v0.1 (Windows) は READONLY / HIDDEN / SYSTEM の属性を複製し、
                                   // ACL・ADS は ReplaceFileW が保つ。リンク (シンボリックリンク・ジャンクション) はリンク先に書き、ハードリンクは hardlink に従う。
                                   // 読み取り専用属性のファイルは v0.1 では書かない (FR-116。属性を外して書き、置換の後に付け直すのは v0.2)。
                                   // Unix のモード・所有者・xattr は macOS / Linux を出荷する版
    hardlink: HardlinkPolicy,      // nlink > 1 のとき。既定値は 07 §5 (OQ-73 で Ask に確定)
    clear_readonly: bool,          // 「読み取り専用を解除して保存」(FR-116 / FR-106): 保存先の読み取り専用属性を置換の直前に外し、置換の後に付け直す (05 §4.2 の手順 5b)
    create_link_target: bool,      // 保存先がダングリングのシンボリックリンクなら、リンク先に新規作成する (リンクは保つ。FR-106、05 §4.1)。確認を経た保存だけが立てる
    backup: BackupPolicy,          // 予約 (v0.5 以降、FR-119 の「保存前の版を 1 世代残す」)。v0.1 / v0.2 は常に None。in_place_backup とは別物
}
enum InPlaceBackup {               // SaveOptions.in_place_backup。write_in_place の事前バックアップ (05 §4.4 手順 4) の扱い。write_atomic は見ない
    Required,                      // 既定。事前バックアップを作る (作れなければ書かずに BackupFailed)。保存中フラグに backup と backup_recorded = true を記録する
    SkipConfirmed,                 // 利用者が「バックアップなしで上書き」を確認済み (BackupFailed の確認で承認した再投入のときだけ、03 §9.3)。
                                   // 事前バックアップを作らず、フラグは backup = None・backup_recorded = false。フラグを書けなくても警告して続ける
}
enum HardlinkPolicy { Ask /*書かずに AtomicUnsupported (detail = Hardlink) を返す。core が利用者に BreakLink / WriteInPlace / キャンセルを選ばせて再投入する*/,
                      BreakLink /*原子的置換で書く (このパスだけが新しい内容になり、他のリンクは旧内容のまま)*/,
                      WriteInPlace /*直接上書き (全リンクが新しい内容になる。乾式走査が前提)*/ }
struct SaveReport { method: SaveMethod, new_stamp: FileStamp, warnings: Vec<SaveWarning> }
enum SaveMethod { Atomic /*一時ファイル + 置換*/, InPlace /*直接上書き*/, NewFile /*Expect::Absent で新規に作成 (置換なし)*/ }
struct PreserveAttrs {             // 置換で保つ属性。既定はすべて true。保てなかったものは SaveWarning::AttrsNotPreserved で知らせる (黙って失わない)
    file_attributes: bool,         // Windows の READONLY / HIDDEN / SYSTEM (v0.1)
    security: bool,                // Windows の ACL (ReplaceFileW が保つ)、Unix のモード・所有者 (macOS / Linux を出荷する版)
    streams_xattr: bool,           // Windows の ADS (ReplaceFileW が保つ)、Unix の xattr・POSIX ACL (macOS / Linux を出荷する版)
}
enum BackupPolicy { None /*v0.1 / v0.2 は常にこれ*/, KeepPrevious /*予約 (v0.5 以降、FR-119): 保存前の版を 1 世代残す。置き場所と名前は入れる版 (v0.5 以降) で 05 が定める*/ }
#[non_exhaustive]
enum SaveWarning {                 // 保存は成功したが知らせること。core はメッセージで示す (保存の結果は成功のまま)
    InflightFlagNotWritten,        // 保存中フラグを書けなかった (下表「原子性の主張」)、または書いたフラグの置き場所の fsync に失敗した (Unix、v0.6。05 §4.1 手順 0d)。警告して保存は続けた。
                                   // write_in_place はフラグを書けなければ書かずに BackupFailed (detail = InflightFlag) を返す (確認を経る)。
                                   // 例外は in_place_backup = SkipConfirmed の再投入で、利用者は痕跡なしの上書きを承認済みなので、この警告を付けて続ける
    AttrsNotPreserved { what: Vec<AttrKind> /*FileAttributes | Security | StreamsXattr*/ }, // PreserveAttrs で求めた属性の一部を保てなかった
    PermissionNarrowed,            // 置換で他の利用者からの権限が元より狭くなった (05 §4.1)
    FsyncFailed,                   // FS が fsync を受け付けなかった (ネットワーク FS・リムーバブル。Unix の一時ファイルは EINVAL / ENOTSUP / EOPNOTSUPP / ENOSYS だけ)。保存は続けた。
                                   // Unix の一時ファイルの EIO・ENOSPC 等は警告ではなくエラー (05 §4.1 手順 3。docs/review/v0.3-findings.md の SAF-46)。ディレクトリの fsync (手順 6) の失敗は警告
    AclNarrowed,                   // (Windows。S-09 の結果次第で置く) 置換のあと DACL が元より狭くなった。PermissionNarrowed との統合も含めて S-09 で決める
    ChangedAfterSave,              // (v0.1 の案の名前は FileIdMismatch) 置換・直接上書きのあとの T が自分の書いたものと確かめられない (FileId か len が自分の書いた tmp
                                   // (直接上書きは開いたハンドル) のものと違う。置換をまたいで識別が保たれない FS (FAT 系・ネットワーク等、05 §5.4) の置換では len か mtime が違う。
                                   // 直接上書きでは、保たれない FS なら mtime の違いでも。
                                   // 保存の直後に他のプログラムが変更した可能性、05 §4.1 手順 7 の確かめ)。new_stamp には自分の書いた値を入れる
                                   // (直接上書きで事後の metadata を取れなかったときは書く前の値。原子的保存で置換の後に事後の metadata を取れなかったときも積み、
                                   // 控えた値を入れる (控えられなかった識別は None、更新時刻は FileTime の最小値)。05 §4.1 手順 7)。次の保存の照合は、中身が同じでなければ Conflict
    BackupNotRemoved { path: FsPath }, // Windows。置換の成功後に退避名を消せなかった (保存は成功。フラグを残す、05 §4.1 手順 7)
    TempNotRemoved { path: FsPath },   // Unix。新規ファイルの link + unlink の退路で、link の後に一時ファイルを消せなかった (保存は成功。一時ファイルは T と同じ実体。フラグを残す、
                                   // 05 §4.1「新規ファイル」・手順 7。docs/review/v0.3-findings.md の SAF-40)
    // v0.3 までの案の EscapeMerge { positions } (03 §8.3 の隣接エスケープを保存の後に警告する) は置かない。v0.4 の M23 で、
    // 書く前の確認 (JobResult::EscapeMerge、§9.3 / 03 §8.3.1) に替えた
}
struct InflightRecord {            // 保存中フラグ 1 つ分 (recovery/inflight/<hash(key)>/<pid>-<seq>.toml、キーは下表「保存中フラグのキー」、配置と書式は 05 §7.5)
    target: FsPath,                // 保存先のパス (フラグのキー)
    pid: u32,                      // 書いたプロセス
    started_at: Option<FileTime>,  // 書いたプロセスの起動時刻 (OS のプロセス作成時刻をそのまま写す。05 §7.5)。pid の再利用と区別する生存確認 (v0.2、05 §5.3) に使う。
                                   // 読めない・書かれていない記録は None (v0.1 は書くだけで、写像には使わない)
    method: SaveMethod,            // Atomic | InPlace | NewFile。保存中フラグは新規ファイルの保存 (Expect::Absent) でも書く
    tmp: Option<FsPath>,           // 一時ファイル (.<name>.eve-tmp-*)
    backup: Option<FsPath>,        // 置換の退避名 (.<name>.eve-bak-*) または直接上書きの事前バックアップの **最終名**
                                   // (書込中の実体は一時名 <最終名>.tmp。05 §4.4 手順 4)
    backup_recorded: bool,         // 直接上書きで事前バックアップを作る記録か。InPlace で in_place_backup = Required なら true、
                                   // SkipConfirmed (バックアップなしの承認) なら false (backup も None)。Atomic / NewFile では false
    backup_complete: bool,         // 直接上書き: 事前バックアップを一時名で書き終えて fsync し、バックアップ名に変えた後に true で書き直す。
                                   // false のまま残っていれば、そのバックアップは不完全 (実体は <最終名>.tmp か、無い)。原子的保存では常に false
                                   // (事前バックアップを作らない。置換の退避名は元ファイルの移動なので、在れば完全。読み分けは下表「中断の痕跡の写像」)
    flag: FsPath,                  // フラグのファイル自身 (後始末で消す)
    malformed: bool,               // フラグを解析できなかった (未知の版・必須キーの欠落・値の不正)。true のとき意味を持つのは target (照会のキー)・pid (ファイル名)・flag と、
                                   // 読めた tmp だけ (method 等の他の欄は見ない)。開くジョブは下表「中断の痕跡の写像」の「上書きの可能性あり」の行で扱い、フラグを消さない
}
struct InterruptedSave {           // 開くジョブが見つけた中断された保存の痕跡 (JobResult::Complete / NewFile の interrupted_save)。
                                   // 記録 × T の有無 × バックアップの状態からの作り方と、案内のキーは下表「中断の痕跡の写像」
    method: SaveMethod,            // InflightRecord.method を写したもの (NewFile / Atomic / InPlace。v0.1 の案の InterruptedMethod は SaveMethod と同じ集合なので置かない)
    backup: Option<FsPath>,        // 実在するバックアップのパス。complete = true なら完全なもの (InPlace は最終名、Atomic は退避名 .eve-bak-*)。
                                   // complete = false なら最終名ではなく実在する一時名 <最終名>.tmp (無ければ None)
    tmp: Option<FsPath>,           // InflightRecord.tmp のうち実在するもの (無ければ None)
    complete: bool,                // backup が完全か。InPlace は InflightRecord.backup_complete、Atomic は退避名のファイルが在れば true (元ファイルの移動なので)
}

struct FsError { kind: FsErrorKind, detail: Option<FsErrorDetail>, source: Option<io::Error /*相当。OS のエラーコードとメッセージ (ログ用。本文を含まない)*/> }
enum FsErrorKind {
    // ── 開く・調べる・一般 ──
    NotFound, PermissionDenied, Busy /*共有違反・ロック。再試行は 05 §4.2*/, InvalidPath /*構文・予約名・循環 (ELOOP)*/,
    DiskFull, ReadOnlyFs, Other, Unsupported /*Port がその操作を実装していない (既定の実装、スワップの無い環境)*/, // キャンセルの変種は持たない (キャンセルは CancelToken と JobError::Cancelled、§4.4)
    // ── 保存 ──
    Conflict { current: Option<Box<FileStamp>> } /*SaveOptions.expected と不一致。何も書いていない。current は照合の時点の保存先 T の Stamp で
                                       (FileStamp は大きいので Box に入れ、Result の Err で値として返す FsError を小さく保つ。docs/review/v0.3-findings.md の STR-B7)、
                                       None = T が存在しない (開いた後に削除された。Expect::Stamp を期待していて T が無い場合で、NotFound ではなくこれを返す)。
                                       Expect::Absent を期待していて T が存在すれば Some(その Stamp)。core は確認の後の再投入で Some なら Stamp(current)、None なら Absent を使う (03 §9.3)*/,
    AtomicUnsupported                /*原子的置換ができない・意味が変わる (ハードリンクの Ask、他ユーザー所有 (Unix: 作った一時ファイルの所有者が T と違い root でない)、
                                       root で所有者を保てない (Unix)、ディレクトリに書込権限なし、FS が非対応、既存の T の rename の EBUSY (Unix。1 ファイルの bind mount ほか)、
                                       ReplaceFileW が元ファイルを変えずに失敗。条件は 05 §4.4 の表が正本)。元のファイルは無傷 (作った一時ファイルは消した)。
                                       core は利用者の確認を経て write_in_place へ (ADR-0016)*/,
    SourceFailed                     /*ReadChunks の供給側の失敗。元ファイルは無傷 (詳細は ChunkError で core が持つ)*/,
    ReplacedMovedToBackup { backup: FsPath } /*Windows の置換途中失敗: 元ファイルは退避名に完全に残る。core は退避パスを必ず提示し復旧を促す (03 §9.3)*/,
    BackupFailed                     /*write_in_place の事前バックアップ、または保存中フラグの書込に失敗 (後者は detail = InflightFlag)。何も書いていない (元ファイルは無傷)*/,
    InPlaceFailed { backup: Option<FsPath> } /*write_in_place の書込途中の失敗。元ファイルは壊れている可能性がある。Some なら事前バックアップは完全で、core はパスを必ず示す。
                                       None は利用者が「バックアップなしで上書き」を選んだ再投入 (in_place_backup = SkipConfirmed)*/,
}
enum FsErrorDetail {
    ReservedName                     /*Windows の予約名 (CON・NUL 等、05 §3)。kind は InvalidPath*/,
    DanglingLink { target: FsPath }  /*リンク先が存在しない。kind は NotFound (v0.1 は確認なしのエラー、03 §9.3)*/,
    ParentMissing { dir: FsPath }    /*親フォルダが無い。kind は NotFound。保存 (新規ファイルの保存先) ではフォルダは作らず何も書かない (01 FR-101 AC-2、05 §4.1)。
                                       metadata / open_read も返し、開くジョブは NewFile.parent_missing に入れる (msg.open.parent_missing、03 §9.2)*/,
    InflightFlag                     /*保存中フラグを書けなかった。kind は BackupFailed (write_in_place のみ。write_atomic では SaveWarning::InflightFlagNotWritten)*/,
    Hardlink { nlink: u32 }          /*HardlinkPolicy::Ask による AtomicUnsupported*/,
    InPlacePattern                   /*v0.2.0 の実装に無い (file.in_place_patterns は予約のまま)。一時ディレクトリ直下の規則 (05 §4.4) に当たるので原子的置換をしない。kind は AtomicUnsupported。
                                       core は確認を出さずに同じジョブで乾式走査 → write_in_place に進む (OQ-34)*/,
    NotAFile                         /*デバイス・FIFO・ソケット (FileKind::Other)。kind は InvalidPath*/,
    Network                          /*ネットワーク上のファイルに到達できない。kind は Other*/,
    CrossDevice                      /*v0.2.0 の実装に無い (Unix の EXDEV は Other に写る。AtomicUnsupported に写すのは v0.3 の M12、SAF-23)。EXDEV。kind は Other (一時ファイルは同じディレクトリに作るので通常は起きない)*/,
    NewFileUnsupported               /*v0.5.1 (Issue #635)。新規ファイルを上書きしない移動で作れない FS (上書きしない移動もハードリンクも持たない。05 §4.1 の「新規ファイル」)。
                                       v0.6 からは、第 3 の退路 (空の T の上への置き換え) も使えなかったときだけ返す。
                                       kind は Other (PermissionDenied にしない。文書に NoWritePermission を付けない、03 §9.7 (e))。何も書いていない*/,
    TargetUncertain                  /*v0.6 の M36。write_atomic の置換が失敗し、保存先が手順 0b の状態と同じと確かめられない (Unix の rename。05 §4.1 手順 8)。kind は OS のエラーのまま。
                                       一時ファイル (新しい内容) と保存中フラグを残している。新規ファイルの第 3 の退路が Busy で終わったときにも付ける (一時ファイルは残さない、05 §4.1)。core は文書を変更ありにし、取消しより優先して返す (03 §9.7.1 の (a))*/,
    EmptyFileLeft { in_use: bool }   /*v0.6 (Issue #635)。新規ファイルの第 3 の退路で作った空の T が残った、または残ったかもしれない (05 §4.1 の「空の T の上への置き換え」の 2〜4)。
                                       in_use は、他のプログラムが T を開いている見込み (再試行しても置き換えられなかった)。
                                       kind は Other。取消しが届いていても Cancelled にせず、この失敗のまま返す。core は文書を変更ありにする (03 §9.7.1 の (a))*/,
}
```

| 規則 | 内容 |
|---|---|
| 責務分担 | **02 (本節)**: trait・型・エラー分類。保存ジョブ内の手順の順序 (エンコード・照合・区分 B の確認・外部変更の照合・`write_atomic`) の正本は **03 §9.3** で、本書 §9.3 は要約のみ。**05**: OS 別の実装手順 (Unix rename + dir fsync、Windows `ReplaceFileW`、属性・ACL・ADS・xattr の保持、`Busy` の再試行間隔、`FsKind` 判定、保存中フラグの配置と命名)。**03**: 開く・保存・再読込・外部変更チェックで core が呼ぶ順序と、エラー → ユーザー向け選択肢の対応 |
| 原子性の主張 | Unix の rename は原子的 (macOS / Linux を出荷する版)。新規ファイルは無いか完成のどちらかで、上書きしない移動もハードリンクも持たない FS の第 3 の退路 (05 §4.1 の「空の T の上への置き換え」、v0.6) だけは、中断で空の T が残り得る (完全な一時ファイルと保存中フラグも残る。保証しない場合は 05 の同じ項)。Windows の `ReplaceFileW` は **原子性を保証しない** (内部で複数段の移動を行う)。保存ジョブの開始時 (一時ファイルを作る前) に保存中フラグ (`recovery/inflight/<hash(path)>/<pid>-<seq>.toml`、配置と命名は 05 §7.5) を書き、完了後に消す。書けないときは、原子的保存では警告 (`SaveWarning::InflightFlagNotWritten`) して保存を続け、直接上書きでは書かずに `BackupFailed` (detail = `InflightFlag`) を返して確認を経る (直接上書きの中断は元ファイルを壊すので、痕跡なしでは書かない。`SkipConfirmed` の再投入だけは警告して続ける)。v0.1 は置換途中の失敗をその場で退避パス付きで報告し、さらに **開くジョブが開くたびに 1 回** `inflight_for` (開くパスとリンク先の正規化パスの 2 キー分) で残ったフラグを調べ、見つかれば下の「中断の痕跡の写像」に従って `Complete` / `NewFile` の `interrupted_save` で返して警告する (存在するファイルでも、直接上書きの中断で中身が壊れている可能性があるため)。フラグの pid が生きているか (他のプロセスが保存中か) の扱いは 05 §7.5。起動時に `list_inflight` で残ったフラグを確認して復旧を提案するのは v0.2。**開くたびに同じディレクトリを列挙して痕跡を探すことはしない** (ファイルが多いディレクトリで開くたびに数百 ms かかるため。`inflight_for` はハッシュで決まるディレクトリだけを読む) |
| Windows の置換の失敗 | `ReplaceFileW` が失敗したときに `MoveFileExW` などの別の置換手段へ自動で切り替えない。元ファイルが無傷の失敗は `AtomicUnsupported` として返し、core は利用者の確認を経て直接上書き (`write_in_place`) へ進む (経路は「原子的置換 → 確認 → 直接上書き」の 1 本)。元ファイルが退避名に移った途中失敗は `ReplacedMovedToBackup` |
| 保存中フラグのキー | `InflightRecord.target` (と `<hash(key)>` のキー) は **親ディレクトリを `canonicalize` したパス + ファイル名** とする (ファイル自身が無くても作れる。保存する側と開く側で同じ規則)。シンボリックリンクはリンク自身のキー (リンクの親を正規化 + リンクの名前) と、リンク先のキー (`readlink` でリンク先の名前を得て、その親ディレクトリを `canonicalize` し直したパス + リンク先のファイル名) の 2 つ。リンク先が無い (ダングリング) ときもこの規則でリンク先のキーを作る (05 §7.5) |
| 二重オープン | 信頼できる `FileId` (`FileMeta.file_id_unique`) とボリュームの一致、**または** canonical のパスの一致で判定する (比べ方の正本は 03 §12.7.6 の 0。05 §5.4)。v0.2.0〜v0.4 の実装は、開くジョブの前に正規化したパスの文字列を比べるだけだった (FileId を使わない)。**v0.5 の M31 で仕様どおりにした** (SAF-28。`FileId` は `FileMeta.file_id_unique` が立つ FS だけで使う。開くジョブの `Identity`、名前を付けて保存の `SaveAsTarget` の照合。比べ方は 03 §12.7.6) |
| ディレクトリの列挙 (`read_dir`、v0.5) | 1 回の呼出しで `dir` の直下を `max_entries` 個まで列挙する (OS の列挙 1 回は区切れない。区切りと積み直しは呼ぶ側の走査のジョブ、03 §12.7.2)。シンボリックリンクは辿らず `Symlink` で返す (辿るかは呼ぶ側が `metadata` で決める)。名前は変換しない (Windows の対にならないサロゲートを含む名前も `OsString` のまま)。`MemFs` と実 FS に同じ契約試験を掛ける (09 §3.4。03 §12.7.8) |
| 直接上書き (`write_in_place`) | 手順は 1 つ (03 §9.3 が論理手順の正本、OS 別は 05 §4.4)。承認後の直接上書きも、`InPlacePattern` による自動の直接上書きも同じ: (0) **乾式走査 (必須、Port を呼ぶ前に core のジョブが行う)**: Snapshot 全体をエンコード + 照合し、書き込まずに表現不能の有無と出力のバイト長を確定する。表現不能があれば Port を呼ばずに位置一覧を返す (03 §9.3 の Unmappable と同じ)。(1) 書き始める前の照合 (`SaveOptions.expected`) → 保存中フラグを `backup_complete = false` で書く (書けなければ書かずに `BackupFailed`、detail = `InflightFlag`) → 元ファイルを切り詰めずに、他のプロセスの書込を禁じる共有モード (Windows は `FILE_SHARE_READ` のみ) で開き、開いたハンドルで再照合 (不一致なら `Conflict`) → 事前バックアップ (必須。開いたハンドルから読む。一時名で書いて fsync し、バックアップ名に変えてから、フラグを `backup_complete = true` で書き直す。失敗なら書かずに `BackupFailed`。`SkipConfirmed` の再投入では作らない) → (2) 出力長 `len` が元より長ければ書く前に領域を確保 (確保できなければ書かずに `DiskFull`) → (3) 先頭から上書きし、最後に長さを `len` に合わせて fsync → 途中の失敗は `InPlaceFailed { backup }` (バックアップなしの再投入では `backup = None`) → (4) 成功後の後片付けは **フラグを消してからバックアップを消す** 順 (逆にすると、間で中断したとき「完全なバックアップがある」と記録したフラグだけが残る)。OS 別の手順は 05 §4.4。乾式走査で表現不能と長さを先に確定するので、書いている途中で表現不能に気付いて元ファイルを半端に壊す経路も、容量不足で壊す経路も残らない (01 FR-105 AC-2)。2 回目のエンコードが乾式走査と異なる長さ・表現不能を返したら (同じ Snapshot なので起きない不変条件違反) 書込を止めて `InPlaceFailed { backup }` |
| 取消し | main は保存を取り消すとき **常に** そのジョブの `CancelToken` を立てる (`JobSpawner::cancel`)。ジョブが置換・上書きの前か最中かを main は観測せず、取消しを無視するかどうかはジョブと Port が決める。**取消しを見る段**: 乾式走査 (05 §4.4 手順 0)、`metadata` / 開く (照合を含む)、置換の前の書込 (`write_atomic` の一時ファイルへの書込はエンコーダが `ChunkError::Aborted` で、`write_in_place` の事前バックアップの書込は Port が `cancel` を見て止める)。止めたら一時ファイル・一時名のバックアップ・保存中フラグを片付け、元ファイルは無傷のまま `JobError::Cancelled` で終わる。**取消しを見ない段**: `write_atomic` の `ReplaceFileW` (新規ファイルは `MoveFileExW`、Unix は rename) の呼出しの開始以降と、`write_in_place` の上書きの開始 (05 §4.4 手順 6) 以降。取り消されていても完了まで進み、成功なら `Saved` を返す (失敗ならその `FsError`)。03 §9.3 手順 5d で `Atomic` のジョブが `InPlacePattern` により直接上書きへ切り替わった場合も同じで、本書込のエンコーダは `Aborted` を返さない。キャンセル済みの `Saved` は採用する (§9.3 の採否表) |
| ハッシュ | 外部変更検知のハッシュ (`ContentHash`、XXH3-64) は 16 MiB 以下のファイルについて **読込ジョブ内** でストリーミング計算 (純 Rust の実装、§13.7) |

**中断の痕跡の写像 (正本)**: 開くジョブは `inflight_for` で得た記録 (pid が生きている記録の扱いは 05 §7.5) を、保存先 T の有無とバックアップの実在で次のように `InterruptedSave` に写す。案内の文言は 04 §15.2、main が出す手順は 03 §9.2。「報告しない」記録は、記録された一時ファイル・退避名 (T と同じディレクトリの `.eve-tmp-*` / `.eve-bak-*`) がどれも **確かに無い** ときだけジョブが黙って掃除する (フラグを `remove_file` で消す。一時ファイル・バックアップは消さない。v0.6、Issue #704: 調べられない・フォルダごと無い・T が無くてフォルダの中身が見えている証拠が無いときは、ボリュームが外れているかもしれないので残す。規則は 05 §4.6)。どれかが実在すれば、報告せずにフラグを残す (残った一時ファイル・退避名を v0.2 の起動時の走査で見つける手掛かりを失わないため。05 §4.6)。

| 記録 (`method` / `backup_recorded` / `backup_complete`) | T | バックアップの実在 | `InterruptedSave` | 案内のキー |
|---|---|---|---|---|
| `InPlace` / true / true | 無し・有り | 最終名が在る | `{ InPlace, backup: Some(最終名), tmp, complete: true }` | `msg.open.interrupted_save` (T が有れば上書きの途中で壊れている可能性がある) |
| `InPlace` / true / false | 無し・有り | 一時名 `<最終名>.tmp` が在る | `{ InPlace, backup: Some(<最終名>.tmp), tmp, complete: false }` (`backup` は最終名ではなく実在する一時名) | `msg.open.interrupted_save_incomplete` (上書きは始まっていない) |
| `InPlace` / true / false | 無し・有り | 一時名も無い | 報告しない (`None`。上書きは始まっておらず、示す痕跡も無い) | — |
| `InPlace` / false (`SkipConfirmed`) / false | 無し・有り | — (作らない) | `{ InPlace, backup: None, tmp: None, complete: false }` | `msg.open.interrupted_save_no_backup` |
| 上書きの可能性あり: `InPlace` / true / true で最終名が無い (外部で消された)、上の行に無い不正な組合せ (`InPlace` / false / true、`Atomic` / `NewFile` で `backup_recorded` か `backup_complete` が true)、解析できないフラグ (`malformed = true`) | 無し・有り | 最終名が無い (または記録から読めない) | `{ InPlace, backup: None, tmp, complete: false }` (`tmp` は記録から読めて実在するものだけ。読めなければ `None`) | `msg.open.interrupted_save_no_backup` (直接上書きが中断して壊れている可能性がある安全側に倒す)。**報告するがフラグは残す** (掃除しない) |
| `Atomic` | 無し | 退避名 `.eve-bak-*` が在る (`ReplaceFileW` の途中) | `{ Atomic, backup: Some(退避名), tmp, complete: true }` | `msg.open.interrupted_save` (元の内容は退避名に完全に残る) |
| `Atomic` | 無し | 退避名が無い | 報告しない (`None`。T は置換の前後どちらでもなく外部で消えたもので、本書の保存の痕跡ではない) | — |
| `NewFile` (v0.6、Issue #635) | 有り (長さ 0) | — (記録された一時ファイルが在り、長さが 0 でないときだけ) | `{ NewFile, backup: None, tmp: Some, complete: false }` | `msg.open.interrupted_new_empty` (新規ファイルの第 3 の退路で、空の T を作った後・置き換える前に中断した。05 §4.1 の「空の T の上への置き換え」。空のファイルとして開き、内容のある一時ファイルの場所を示す)。ほかの経路の中断の後に他者が空の T を作っても同じ組になり得るので、一時ファイルの末尾が切れている可能性も示す |
| `Atomic` / `NewFile` (上の行を除く) | 有り | — | 報告しない (`None`。T は完全: 置換・作成の前の版か後の版のどちらか) | — |
| `NewFile` | 無し | — | `{ NewFile, backup: None, tmp, complete: false }` | `msg.open.interrupted_new` (「保存が完了していません。ファイルは作成されていません」。新規作成の途中で中断した痕跡) |

**報告した記録を消す時機 (v0.1)**: 「報告する」行の記録は開くジョブが消さないので、そのままでは同じファイルを開くたびに同じ警告が出る。v0.1 は、**同じ保存先 T への保存が成功したとき** に消す: 保存の成功の後片付け (`write_atomic` / `write_in_place` が自分のフラグを消す段、05 §4.1 手順 7 / §4.4) で、Port は同じキーのディレクトリ (`recovery/inflight/<hash(T)>/`) に残る **自分の今回の記録以外の記録** (他の pid と、同じ pid の前の保存の記録) も消す (一時ファイル・バックアップは消さない。ただし記録された一時ファイル・退避名 (`.eve-tmp-*` / `.eve-bak-*`) が実在する記録は消さずに残す。T がある間は上の表で報告しない行になるので警告は繰り返さない。05 §4.1 手順 7)。T が完全な新しい内容になったので、前の中断の痕跡は T の状態を説明しなくなるため。案内で示したバックアップ・退避名のファイルは残り、利用者が手で扱う。書いた他のプロセスが動いている記録は消さない (v0.6。05 §4.1 手順 7・§5.3)。

`tmp` はどの行も `InflightRecord.tmp` のうち実在するもの (無ければ `None`)。1 つのパスに報告する記録が複数あれば、表の上の行に当たるものを 1 つ返す (「上書きの可能性あり」の行は `Atomic` / `NewFile` の行より上なので、不正な組合せの `Atomic` / `NewFile` の記録はそちらで扱う)。

### 4.6 eve-core のモジュール所有境界

`eve-core` は最大の crate であり、複数の作業者 (人間・AI エージェント) が同時に触ると衝突しやすい。crate を割らずに、内部モジュールの所有境界で衝突を防ぐ (ADR-0003 (c)、ADR-0033、OQ-126。いずれも確定)。

**実装との関係** (2026-11-04、確定 (ユーザー回答)): 下の表が eve-core のモジュール構成の **正本** である。v0.2 までの実装は表と違い、`editor/` の下に約 40 のファイルが平らに並ぶ (検索・io・ジョブ・意味的 UI モデルの論理が `editor/` に混在し、ジョブ表 (`Pending`) とジョブの結果の振り分けが `editor/file.rs` にある)。**実装を表に合わせる** (仕様を実装に合わせない)。移動は v0.3 の M14 (08 §2.4) で行い、最初の PR でファイルごとの移す先の計画を作る。表に無い役割 (編集コマンド・行操作・クリップボード・設定の再読込・スワップ・起動時の処理など) の置き場所は、その計画で決めて本表に行を足す。移動の途中は、移した分だけを表のとおりにする。

| モジュール | 所有するもの | 所有する仕様節 (例) |
|---|---|---|
| `document/` | Document、Transaction の適用、Undo 履歴、保存点 | 02 §5.1〜5.2、03 §6〜7 |
| `view/` | View、Selection の格納、Motion | 03 §4〜5 |
| `command/` | CommandRegistry、高速経路、権限判定フック | 02 §6、07 カタログ |
| `keymap/` | キーマップ解決 (K1〜K8) | 02 §7.2 |
| `layout/` | Frame 生成、レイアウトキャッシュ、テーマ段の適用 | 02 §8、03 §14 |
| `search/` | 検索ジョブの要求と結果の採否 | 03 §12 |
| `io/` | 開く・保存・再読込・外部変更チェックの論理手順 | 03 §9 |
| `jobs/` | ジョブ表、キャンセル、Revision 照合 | 02 §9.3 |
| `ui_model/` | 意味的 UI モデル (Overlay / Message / Status / Hint) の状態遷移 | 03 (意味的 UI モデル) |
| `editor.rs` | `Editor` ファサード、`Query` 応答、`EditorEvent` の発行 | 02 §5、§10.1 |

- 各モジュールは `pub(crate)` の API だけを隣に見せる。`eve-core` の `pub` は `Editor` と境界型の再公開に限る。
- 各モジュールの `mod.rs` 冒頭に「所有する仕様節」を `//! spec: 03 §6–7, 02 §5` の形で書く ([§17](#17-ai-連携に適した開発構成))。v0.2 までの実装には無い (表の構成になっていないため)。M14 でモジュールを作るときに書く。
- 人間とエージェントへの割当表 (`docs/ownership.toml`) の形と運用は 11-dev-workflow。

**v0.2 までのファイルの割当 (v0.3 の M14、2026-11-05、docs/review/v0.3-findings.md の STR-A2)**: 移動は区分ごとに 1 本の PR で行い、各 PR で M13 のゴールデン・スナップショットとすべての試験が変わらないことを確かめる。移すときに `pub(super)` は `pub(crate)` にし、各モジュールの `mod.rs` の冒頭に `//! spec:` を書く。大きいファイルの分割 (`file.rs` → `io/` の各ファイル、STR-B1。overlay・layout・search、STR-B6) は、移動の後に別の PR で行う。

| 区分 | 移すファイル (v0.2 の場所) |
|---|---|
| `document/` | `document/*`、`eol.rs` (改行コードの変換の ChangeSet)、`editor/eol.rs` (`file.set_line_ending` の実行) |
| `view/` | `editor/motion.rs`・`editor/mouse.rs`・`editor/view_cmds.rs` |
| `command/` | `editor/command.rs`・`editor/context.rs` (`when` の式)・`editor/edit.rs`・`editor/line_ops.rs`・`editor/clipboard.rs` |
| `keymap/` | `editor/keymap.rs`・`editor/default_keymap.rs`・`editor/user_keymap.rs` |
| `layout/` | `editor/layout.rs` と `editor/layout/`・`editor/theme.rs` (テーマ段の適用)・`editor/state/wrap_scroll.rs` |
| `search/` | `search.rs` と `search/`・`editor/search_state.rs` |
| `io/` | `editor/file.rs`・`editor/external.rs`・`editor/swap.rs`・`editor/swap_recovery.rs`・`editor/save_all.rs`・`editor/startup.rs`・`editor/leftover_offer.rs`・`editor/snapshot.rs`・`editor/config_reload.rs`、crate の直下の `io_jobs.rs`・`fs.rs`・`fspath.rs`・`content_hash.rs`・`interrupted.rs`・`last_version.rs`・`leftover.rs`・`paths.rs`・`replacing.rs`・`rescue.rs`・`secret.rs`・`unmap.rs` |
| `jobs/` | `jobs.rs`・`cancel.rs` |
| `ui_model/` | `editor/overlay.rs`・`editor/palette.rs`・`editor/message.rs`・`editor/chrome.rs`・`editor/help.rs`・`editor/config_report.rs`・`editor/search_bar.rs`・`editor/quit_saving.rs` |
| `editor` (ファサード) | `editor/mod.rs`・`editor/state.rs`・`editor/query.rs`・`editor/buffer.rs` (文書の集合)。上の表の `editor.rs` は、`EditorState` が大きいので 1 ファイルにせず `editor/` のフォルダのままにする |
| crate の直下 | `time.rs` (`Clock` の Port と `Tick`。どの区分からも使う境界の型)・`lib.rs` |

### 4.7 v0.1 の対象 OS と移植性の維持

v0.1 は Windows 版だけを出荷する (01 NFR-401、確定 (ユーザー回答))。Linux は v0.2 で出荷し、macOS は 1.0 の後 (v1.x) に出荷する (実機の確保が前提。確定 (ユーザー回答)、OQ-15、ADR-0045) ので、そのときに構造を作り直さないよう、次を守る。

**用語** (09 などの他文書もこの名前で参照する):

- **core 系 crate**: `eve-text` / `eve-encoding` / `eve-core` / `eve-view` / `eve-config` の 5 つ。OS 非依存で、端末クレート・tokio に依存しない (R1)。
- **Linux CI の対象 crate**: core 系 crate + `eve-host` + `eve-testkit`。v0.1 から PR ごとに Linux x86_64 でビルドとヘッドレスのテストを通す (09 §6)。`eve-platform` の Unix の実装と `eve-tui` は含めない (macOS / Linux を出荷する版で加える)。**v0.2 の M7 (2026-11-01)**: `eve-platform` を加えた (Unix の保存 `UnixFs` の試験が Linux で走る。README §3.9 の 2 本目)。続けて `eve-tui` と bin (`evoeditor`) を加えた (Linux の端末の入出力が入った 5b。e2e は Windows だけのまま、Linux の e2e は 7 本目)。8 本目で `eve-test-helpers` (保存の途中の kill テストの補助プロセス `save`。09 §3.6 (6)) を加えた。`eve-host` が Linux でビルドできるよう、`eve-platform` は v0.1 でも Unix 向けにビルドが通る空の実装 (Port と Host 部品が「未対応」を返す) を持つ。Linux CI のヘッドレスのテストは `eve-testkit` の偽 Port で動かす。
- **開発用の道具**: `xtask` と `eve-docs-tables` は Windows と Linux の両方でビルドでき、どちらの OS の CI ジョブからも呼べる (`cfg` で片方の OS を除外しない。09 §6.2 のジョブがどちらの OS で走っても同じ結果になる)。

| 項目 | v0.1 の扱い |
|---|---|
| core 系 crate | OS 非依存のまま (R1 / R3、NFR-406)。`cfg(windows)` を書かない。Linux CI の対象 |
| `eve-host` | OS 共通部はそのまま (`cfg` を書かない)。シグナル・コンソールイベントの受信は eve-platform の Host 部品を呼び、v0.1 で実装するのは Windows の受信 (コンソールハンドラ) だけ。Linux CI の対象 |
| `eve-platform` | Port の trait (§4.4 / §4.5) と OS 別の実装規則 (05) は Unix の分も仕様として残す。v0.1 の実装は Windows だけで、Unix の実装 (rename + fsync、モード・所有者、`lstat` / `st_nlink`、XDG のパス、シグナル、クリップボードの外部コマンド、Keychain 等) は macOS / Linux を出荷する版 |
| `eve-tui` | Windows Terminal と conhost を対象にする (01 NFR-402)。crossterm の Unix 経路はビルドが通る状態を保つが、v0.1 では検証しない |
| `Frontend` trait | v0.1 で使うのは `init` / `start_input` / `surface_size` / `render` / `apply_effect` / `restore` / `emergency_restore_info` / `wake_after`。`suspend` / `resume` (Unix のジョブ制御) は trait に残し、TUI の実装は macOS / Linux を出荷する版 (v0.1 の Windows では no-op)。`RenderOutcome::SurfaceChanged` は予約で、TUI は常に `Done` を返す (§9.2) |
| 国際化 | MessageKey による外部化は v0.1 から。言語は `ja` 固定で、言語の選択は持たない (§12.2)。言語の追加は言語ファイルを足すだけで入る |
| 文書の集合 | 内部は集合のまま。v0.1 は単一文書 (§5.1) |

## 5. 状態モデル

### 5.1 所有構造

```
Editor (ファサード。frontend と Host が触る唯一の入口)
├─ state: EditorState
├─ registry: CommandRegistry
├─ keymap: Keymap                // 保留中のキーシーケンス (チョード) を持つ。chord_since / which_key_shown (which-key の表示の状態) も Editor が持つ
└─ ports: Ports                  // §4.4。v0.2.0 では保持するだけで読まない (v0.3 の M14 で整理する、STR-B2)

EditorState
   ├─ documents: BTreeMap<DocumentId, Document>
   │    └─ Document { text: Text /*TextStorage の実装 (eve-text)*/, path: Option<FsPath>, disk_stamp: Option<FileStamp> /*FileId は disk_stamp.file_id*/,
   │                  canonical: Option<FsPath>, file_id_unique: bool, loading_file_id: Option<FileId> /*v0.5 の M31: 同じファイルの判定 (03 §12.7.6)。loading_file_id は disk_stamp が無い間 (読込の完了の前) だけ使う Identity の識別。境界の型には出さない*/,
   │                  format: TextFormat { encoding, has_bom, default_eol, eol_stats, invalid_bytes, pua_escape, escape_encoding /*v0.4 の M23: 本文のエスケープ文字がどの文字コードのバイトか (03 §8.3.1)*/,
   │                                       roundtrip: RoundtripSummary /*v0.1〜v0.3: 区分 B の検出の結果 (行の数 + 先頭 100 行の位置)。v0.4 は保持方式の要約 (件数と状態)。記録は下の preserved (03 §8.7.1)*/,
   │                                       long_line_threshold /*開いたときの閾値*/, long_lines /*閾値を超える行の数*/ },
   │                  preserved: PreservedMap /*v0.4: 保持方式の記録 (元のバイト列と文書の位置。編集で写像し、Undo / Redo で戻る。TextFormat には入れない、03 §8.7.1)*/,
   │                  revision: Revision, history: UndoHistory { .., saved: Option<NodeId> },
   │                  read_only: ReadOnlyReasons /*理由の集合 (下記)*/, attribute_released /*読み取り専用属性を解除した (03 §9.6)*/,
   │                  invalid_bytes_released /*v0.4 の M23: 不正バイト (InvalidBytes) を解除した。同じ文書の再読込で解除を持ち越す (03 §8.3.1)*/,
   │                  external_seen: Option<FileStamp> /*外部変更の確認で「無視」を選んだ状態 (03 §9.5)*/,
   │                  load_state /*Loading | Partial | Ready | Failed。Partial は v0.4 の M25 (先行表示の間。本文は固定の先頭、03 §9.2.1)*/, load_percent, display: DisplaySettings,
   │                  load_total /*v0.4 の M25: 最後の Progress.total (ファイルの大きさ)。先行表示の行番号の欄の幅の推定に使う (03 §11.4)*/,
   │                  stdin: Option<StdinDoc> /*v0.4 の M25: 標準入力の文書だけ Some (03 §9.2.2)。持ち主は Document で、core だけが書く。
   │                         StdinDoc { bytes_read: u64 /*読んだバイト数。読込の間は Progress.bytes (受け取った量)、読み終えたら StdinDone.bytes (開いた量) にし、status.loading_bytes と「途中まで ({size})」の size に使う
   │                                                   (パイプに残った分と eve-stdin が読んでいる途中の分は含まない。止めたときは受け渡し待ちの分を取り込んだ後の量)*/,
   │                                    pristine: bool /*読み込んだだけ。StdinDone の適用で立て、本文を変える Transaction の適用で外す (Origin を問わない。
   │                                                     駆動 API の Ai / External を含む。読込そのものは Transaction を作らない)。Undo では戻さない。スワップの対象の判定に使う*/ }*/,
   │                  /*表示層のキャッシュ 2 つ (行の表示単位・長大行の列の索引)。v0.3 の M14 で layout 側へ移す (STR-B2)。v0.4 の M25 の長大行の索引の覚えは、
   │                    どの Revision の本文に対して正しいかを覚え (鍵は行頭の位置と表示の設定)、Revision が進んだら 03 §14.4 の「編集」で引き継ぐか捨てる*/ }
   │                  // 編集の可否 = read_only が空 かつ load_state == Ready。読込中は load_state から導出し、理由の集合には入れない
   │                  // pending_changes (§5.3、v1.L)・language (v0.5)・decorations (v0.6) は最初の利用者の版で足す
   ├─ views: BTreeMap<ViewId, View>
   │    └─ View { doc: DocumentId, selection: Selection, scroll: ScrollPos { top: ByteOff /*先頭可視行の行頭*/, wrap_idx: u32 /*折り返し ON での行内の表示行 (v0.2)*/, left_col: u32 /*水平スクロール*/ },
   │              goal_dcol: Option<u32> /*上下移動の目標の表示列*/, wrap: WrapSettings, cursor_affinity /*折り返し位置のカーソルの前後*/ }
   │              // 表示面の大きさは View ではなく EditorState.viewport / surface が持つ (v0.x は 1 Window)。v0.5 の複数ペインでは、
   │              // View の可視の大きさはその View を表示するペインの本文の矩形 (03 §9.9 の PANE-3)。どの View も高々 1 つのペインに属する
   ├─ windows: Vec<Window>          // v0.x は 1 つ
   │    └─ Window { id: WindowId, root: ViewId /*v0.4 まで*/ }
   │         // v0.5 の M30 で Window { id, root: LayoutNode, focus: PaneId, pane_recent } に置き換える (レイアウトの木。葉 = ペイン
   │         // Pane { id, view /*表示中*/, views: BTreeMap<DocumentId, ViewId>, recent }。型と規則の正本は 03 §9.9 の PANE-1〜PANE-3)
   │         // フォーカスとオーバーレイは Window の外 (EditorState.overlay: Option<Overlay>、検索バーは search_bar)。複数 Window の版で Window に移す。
   │         // オーバーレイと検索バーは Window に 1 つで、開いた時点のフォーカスのペインに対して働く (03 §9.9 の PANE-6)
   ├─ clipboard (内部レジスタ)、search / search_bar (検索の状態と検索バー)
   ├─ pending: BTreeMap<JobId, Pending>   // 未完了のジョブ (下記の「ジョブ表」)
   ├─ continuations: BTreeMap<JobId, Continuation>   // 保存の完了の後に続ける操作 (Quit / Reopen / Close、03 §9.7)
   ├─ find_job: Option<JobId>       // search.next / prev の単発の検索 (FindNext) を 1 つだけ持つ (§9.1)
   ├─ message / unread / message_log (メッセージ行と履歴、04 §8.6)
   ├─ events: Vec<EditorEvent> (drain_events で取り出す、§10.1)
   ├─ config: eve_config::Config、roles: Arc<RoleStyles> (解決済みテーマの 4 段 Style 表)、locale、user_theme
   └─ 03 の各機能の状態 (全保存 save_all・終了の連鎖 quit_chain / quit_wait / quit_abort・スワップ swap・置換途中の痕跡 leftovers・
      表現不能の強調 unmappable_marks・利用者が確認済みの印 lossy_ok / readonly_ok / link_create_ok など)。v0.2.0 では 58 個のフィールドが
      平らに並ぶ。v0.3 の M14 で部分構造 (UiState・SearchUi・QuitState・SaveApprovals・JobTable など) にまとめる (STR-B2)
```

- **文書の集合**: `documents` は v0.1 から集合 (SlotMap) のまま持つ。v0.1 は単一文書で、UI と CLI は 1 つの文書だけを扱い、別のファイルを開くと今の文書を置き換える (集合に 2 つ入るのは置き換えの途中だけ、03 §9.2。その間、旧文書は表示し続けるが編集を受け付けない: 読み取り専用として扱い、`ReadOnlyReasons` には入れず「置き換えの読込中」であることから導出する)。複数文書 (FR-103) は v0.2 で UI (バッファ一覧・`buffer.*`) と CLI の複数パスを足すだけで入れる (公開面を壊さない、01 §4.4)。
- **Document と View の分離**: 同じ Document を複数 View で開ける (分割、v0.5)。選択はビューごと。v0.1 は Window が View を 1 つ持つだけで、`LayoutTree` の型は分割と同時に入れる (内部構造、ADR-0028)。**v0.5 (M30)**: Window の編集面をペイン (レイアウトの木の葉) に分け、各ペインが「文書 → View」の表を持つ (同じ文書を 2 つのペインで出すと View は 2 つ)。本文・Undo の履歴・保存点は文書に 1 つで共有し、選択・スクロールは View (ペイン) ごと。規則の正本は 03 §9.9。作り替えは、見た目を変えない `refactor` の PR を先に入れてから分割を入れる (03 §9.9 の PANE-14)。
- **ID による参照**: 相互参照は `DocumentId` / `ViewId` で行い、所有権の循環や `Rc<RefCell>` を避ける。集合は ID の順に並ぶ `BTreeMap` で持つ (v0.1 の案の `SlotMap` は使わなかった。ID は単調増加の通番で再利用しない)。
- **ジョブ表** (`pending`): 未完了のジョブの `JobId` → `Pending`。`Pending` の変種がジョブの種別と、結果の採否に要るもの (対象の文書・投入時の Revision・保存先など) を持つ。Revision の照合が要る種別 (`FindNext`・`ReplaceAll`・`ReplaceUnmappable`・`Save`・`SwapRead` など) だけが Revision を持ち、全種別に一律の `base` は持たない (`JobRequest.base` は使わない)。キャンセル済みの印は持たない (`JobSpawner::cancel` がトークンを立て、結果の `Failed { Cancelled }` で行を消す)。表に無い `JobId` の結果は黙って捨てる。v0.2.0 では `Pending` と結果の振り分け (`on_job_result`) が `editor/file.rs` にあり、v0.3 の M14 で `jobs/` に移す (02 §4.6、STR-B1)。
- **Selection は最初から複数 Range** (v0.1〜v0.4 は 1 個に制限。複数カーソル FR-211 は v0.5 の M32 で入れ、上限は 10,000 個。03 §4.5)。後から複数にすると全コマンドの書き直しになるため、型は v0.1 から配列にする。
- **Window 単位**: Frame は Window ごとに生成する API とする (v0.x は 1 Window)。入力も `Editor::handle_input(window: WindowId, ev)` で宛先 Window を受ける。v0.5 の複数ペインでも Window は 1 つで、入力の宛先のペインはフォーカスのペイン (キー) か、マウスの入力が指す View のペイン (03 §9.9 の PANE-7)。
- **保存点 = 履歴ノード ID** (FR-204): dirty 判定は `Some(history.current) != history.saved` で行う。Revision は単調増加するため、Undo で保存時点に戻ったときに「未変更」と判定するには履歴ノードの同一性が要る (03 §7.4)。保存ジョブ完了時に「Snapshot 取得時点のノード」を `saved` にする (保存中の編集は許可され、その分は dirty のまま残る)。ただし完了時にそのノードが `base`・`undo`・`redo` のどこにも無ければ (保存中に Undo してから新しい編集をして redo ごと捨てた、予算の破棄で底より古くなった) `saved = None` とする (03 §7.4、INV-H3)。
- **`NodeId` は文書ごとの単調増加の通番 (`u64`)** で、破棄したノードの番号も再利用しない。スタック上の深さ (位置) では表さない: 予算超過で底のノードを捨てると深さがずれ、別の内容の位置が保存点と一致して「未変更」と誤判定する (FR-107 の確認が出ずに未保存の内容を失う)。結合で内容が変わったノードには新しい番号を振り直す。保存点に戻れなくなったら (redo の破棄・底の破棄で古くなった) `saved = None`。規則の詳細は 03 §7.1 / §7.4。
- **Undo の構造** (確定 (ユーザー回答)、OQ-114): v0.1 は **線形の 2 本のスタック** で実装する。`NodeId` の意味は木構造でも同じ (位置の通番)。API (`undo` / `redo` / `seal` / `is_dirty` と `history.saved`) は木構造と同じにし、`document/` モジュールの中に閉じる。履歴は永続化しない (OQ-18) ので、木構造 (FR-213、v1.L) への入れ替えは crate の内部で完結する。
- **改行コード** (元の改行を保持する。確定 (ユーザー回答)、OQ-04): `default_eol` は **新規に挿入する改行** の既定であり文書全体の改行コードではない。混在は `eol_stats` で表す。**新規文書 (無題・存在しないパス) の `default_eol` は全 OS で LF** (確定 (ユーザー回答)、OQ-04。`native` は設定の選択肢として残す)。
- **読み取り専用の理由** は **複数の理由の集合** `ReadOnlyReasons` で保持する (理由は同時に複数付き得る。例: 読み取り専用属性のファイルで不正バイトも含む)。変種の一覧・付く時点・解除の可否と版・表示の優先順の正本は 03 §9.6 の表で、本書は型の形だけを定める。v0.1 は理由の表示と編集の拒否だけで、解除のコマンド (`file.toggle_read_only`、07 カタログ、v0.2) は無い。不正バイトを含む文書の回復の手段は「文字コードを指定して開き直す」(FR-111)。

```rust
// eve-core (Document の状態。境界型ではない)
enum ReadOnlyReason {              // 変種名は 03 §9.6 の表と同じ。宣言順は 03 §9.6 の表の行の順 (= 表示の優先順) に合わせる (下の並びは名前の一覧)
    FileAttribute, UserRequested, NoWritePermission, InvalidBytes, StatefulEncodingWithInvalidBytes,
    Binary, LargeFileViewer, LoadIncomplete,
}                                  // 「読込中」は理由にしない (load_state が Loading / Partial であることから導出する)。
                                   // v0.1 の LongLine (長大行を含む文書) は v0.2 で char 近似モードの編集に置き換えたので無い (03 §11.5.1)
struct ReadOnlyReasons(u16);       // ビットセット (理由ごとに 1 ビット)。insert / remove / contains / is_empty / iter (優先順)
impl ReadOnlyReasons { fn primary(&self) -> Option<ReadOnlyReason>; } // 表示に出す 1 つ (優先順で先頭)。ステータスと msg.edit.read_only の {reason} に使う
```

### 5.2 変更の唯一の経路

```
Command 実行 ─▶ Transaction 生成 (ChangeSet + selection_before/after + Origin)
            ─▶ Document::apply(tx)   ← 文書テキストを変える唯一の関数
                 ├─ revision += 1
                 ├─ UndoHistory へ記録 (結合規則は 03。削除テキストの持ち方は §14.1)
                 ├─ 全 View の selection / scroll を ChangeSet で写像
                 ├─ Decoration / 検索結果 の位置を写像 (または無効化)
                 ├─ EditorEvent::DocumentChanged を発行 (§10.1)
                 └─ 変更通知を内部購読者へ (EmergencySnapshot、(v0.2) swap、(v0.6) syntax、(v1.L) lsp / ai)
```

- `Origin` の例: `User` / `Command(id)` / `Paste` / `Reload` / `Recovery` / `Ai{request, proposal}` / `Plugin(id)` / `External(ClientId)` / `Lsp` / `System` (利用者の選択を受けて core が組み立てる編集。03 §8.6 E3 の表現不能文字の置換。Undo 可で、前後と結合しない)。Undo の結合可否、監査ログ、AI 提案の識別に使う。**列挙の正本は 03 §6.3** (本書と 00 は例示)。`External` は駆動 API・MCP サーバ等の外部クライアントで、監査・Undo 結合の規則は `Plugin` と同じ。Undo/Redo で適用される Transaction は独立した Origin を持たず、「元の Origin + `is_undo` フラグ」とする (監査で元の主体が分かる、OQ-59)。
- **非メインスレッドへの公開**: `eve-host` は Editor の状態を変える呼出し (`handle_input` / `on_job_result` 等) の直後に毎回、変更された文書のスロットだけ `EmergencySnapshot` を更新する (§11.2.1)。
- 外部 (LSP の編集、AI の Proposal、プラグイン、駆動 API) も **必ず Transaction として core に渡す**。core 以外が rope を直接変更することはできない。`eve-text` の可変 API (`Text::apply`) は crate をまたいで eve-core から呼ぶので Rust の可視性だけでは閉じられない。`#[doc(hidden)] pub` にし、`xtask check-deps` (clippy の `disallowed_methods`) で eve-core の `document/` モジュール以外からの呼出しを禁じる (§4.3 R3 と同じ検査)。

### 5.3 Revision とスナップショット

- `Revision` は Document ごとの単調増加整数。**型は eve-view が定義する** (境界型の ID 型、§12.2)。eve-text の `Snapshot` は Revision を持たない (eve-text は他の `eve-*` に依存しない)。Revision と Snapshot を結びつけるのは Document (eve-core) で、ジョブ・退避・購読者へは常に `(Snapshot, Revision)` の対として渡す。
- ジョブ・サービスには `(DocumentId, Revision, Snapshot)` を渡す。結果を受け取ったとき Revision が進んでいれば、(a) ChangeSet の合成で位置を写像して採用、または (b) 破棄して再要求、をジョブ種別ごとに決める。
- **v0.1 の規則 (ADR-0031、確定)**: v0.1 では **(a) の写像を使わず**、`pending_changes` は作らない。Revision が進んでいた結果は、ジョブ種別ごとに「採用 (Revision に依らない結果)」か「破棄 (必要なら再要求)」のどちらかにする。種別ごとの採否の正本は [§9.3 の採否表](#93-ジョブとキャンセル) (保存は Snapshot と履歴ノードで足りるので採用、検索の一致は編集で無効にして 300 ms の静止後に可視範囲から再検索 (300 ms は定数。設定キーにしない)、Undo の実体化は Revision ではなく `SliceKey` で決める)。
- **v1.L 以降の `pending_changes` (写像用の変更ログ) の保持規則**: 最初の利用者 (AI 提案・LSP 診断) と同時に導入する。件数の上限は設けない (上限は下の 3 のバイト量)。
  1. 保持範囲は「その文書に対する **最古の未決ジョブ / サービス要求の base Revision**」以降。未決要求がなければ空。
  2. 保持範囲のうち、どの未決要求の base にも当たらない区間の ChangeSet は `compose` で 1 つに畳み込む (要求 k 個に対し ChangeSet は最大 k+1 個)。
  3. 上限は **バイト量** (ChangeSet の挿入テキスト + 固定オーバーヘッド。既定 16 MiB、設定キーは 07)。超過したら最古の要求を「写像不能 = 失効」として通知し、保持範囲を縮める。
- 位置写像の結果は `Mapped(pos)` / `Overlapped` の 2 値。`Overlapped` の扱い (失効・破棄) は利用側が決める。

### 5.4 Editor の公開 API (正本)

`Editor` は eve-core の `pub` の唯一の入口 (§4.6) で、Host・frontend・テストのハーネス・(後の版の) 駆動 API はこれだけを使う。すべてメインスレッドから呼び、どのメソッドも I/O をせずブロックしない (ADR-0020)。

| メソッド | 呼ぶ者・時期 | 内容 |
|---|---|---|
| `new(ports: Ports, config: Arc<ResolvedConfig>, caps: Capabilities) -> Editor` | `Host::start` (`Frontend::init` の後、§9.5) | 空の EditorState を作る。I/O もジョブ投入もしない |
| `open_initial_files(files: &[InitialFile], read_only: bool, forced: Option<Encoding>)` | `Host::start` (最初の大きさを渡した後、最初の Frame の前) | CLI で渡された開き方。`InitialFile { target: InitialTarget, line: Option<usize>, col: Option<usize> }` (複数のパスと `path:行:桁` / `+行`、v0.2)。**v0.4 の M25 の (9)**: 標準入力 (`-`) を表すため、v0.2 の `path: String` を `target: InitialTarget` に替えた (`enum InitialTarget { Path(String), Stdin(StdinKind) }`、`enum StdinKind { Terminal, File, Stream }`。v0.5 の M29 で `Stdin { terminal: bool }` から替えた。パスだけのときは `InitialFile::path(p)`)。標準入力の種類 (端末・ふつうのファイル・それ以外) は Host が標準入力を移す前に判定して入れ (05 §9.1 / §9.2)、端末でなければ Host は `JobPorts.stdin` に `StdinSource` を入れる。`File` は流し直せる入力で、書く手段の無い内容の案内 (`msg.stdin.unsaveable`。それ以外は `msg.stdin.unsaveable_copy`。03 §9.2.2) に使う。core は `Terminal` なら空の無題の文書と `info.stdin.terminal`、そうでなければ `JobKind::OpenStdin` を投入する (03 §9.2.2。`StdinSource::take` で端末を判定しない)。空なら無題の文書。`read_only` は `--readonly`、`forced` は `--encoding`。パスの正規化 (`Paths::normalize`) と開くジョブの投入は core が行う。1 つのパスだけの `open_initial(path: Option<&str>, read_only: bool)` と `open_initial_with(.., forced)` も持つ (テスト用)。v0.1 の案の `OpenRequest` は置かなかった |
| `configure(c: StartupConfig)` (v0.3 の M14) | Host (`start` / `run` の前、設定・テーマ・言語・ログの場所などを渡すたび) | 起動の前の設定を当てる。`StartupConfig` の `None` の項目は変えない。Host は `EditorState` に直接触らない (`state_mut()` は試験と testkit だけ。clippy の `disallowed-methods` で製品のコードから禁じる。docs/review/v0.3-findings.md の STR-B3) |
| `report(r: HostReport)` (v0.3 の M14) | Host (`start` の中: 最初の大きさ。最初の Frame の後: 設定の診断。クリップボードの書込・取得の結果を受けた `step` の中: 切り替えの理由) | Host が知った事実 (`Viewport { cols, rows }`・`ConfigDiagnostics { file, diagnostics }`・`ClipboardFallback { reason }` (v0.3 の M16)) を渡す |
| `handle_input(window: WindowId, ev: InputEvent)` | Host (`HostMsg::Input`) | キーマップ解決 (§7.2) → コマンド実行 |
| `on_job_result(out: JobOutput)` | Host (`HostMsg::Job`) | ジョブ結果の採否 (§5.3) と状態の更新 (§9.3) |
| `tick(now: Tick)` | Host (各 step の先頭・各メッセージの処理の直前・最後、§9.2。`now` は `Clock::now()`) | Editor の「今」を `now` に更新し (§4.4「時刻の源」)、期限の来たもの (チョードの曖昧の解決、Undo 結合の区切り、検索の静止 300 ms、(v0.2) スワップ) を処理する |
| `next_deadline() -> Option<Tick>` | Host (待機の前) | 次に `tick` が要る時刻。`None` なら無期限に待ってよい (NFR-204)。Host はこれと、自分の描画の間引きの期限・`Frontend::wake_after` (§9.2) の早い方まで待つ |
| `drain_effects() -> Vec<Effect>` | Host (各 step) | 溜まった Effect (§6.3) を取り出す |
| `drain_events() -> Vec<EditorEvent>` | Host (各 step) | 溜まった EditorEvent (§10.1) を取り出し、内部購読者・駆動 API に渡す。`EmergencySnapshot` のスロットの更新はこれに依存しない (下の `take_snapshot_updates`) |
| `take_snapshot_updates() -> Vec<DocumentId>` | Host (Editor の状態を変える呼出し (`open_initial` / `handle_input` / `on_job_result` / `tick` / `execute`) の直後に毎回) | 前回の呼出しから退避用の公開物が変わった文書 (Transaction の適用・保存の完了・読込の完了・閉じた文書) を返す。Host はそれぞれ `emergency_snapshot(doc)` でスロットを更新する (§11.2.1)。`step` が `Signal` / `Fatal` で抜ける前に処理済みのメッセージの分は必ず公開されている |
| `needs_render() -> bool` / `frame(&mut self, window: WindowId) -> Option<Frame>` | Host (各 step) | 前回の Frame から状態が変わったか / 可視範囲の Frame の生成 (§8) |
| `query(&self, q: &Query) -> Result<Answer, QueryError>` | テスト・(後の版の) 駆動 API | 読み取り専用の問い合わせ (§10.1 X18、型は §10.1)。副作用なし |
| `execute(inv: CommandInvocation) -> CommandResult` | テスト・駆動 API・(後の版の) AI / プラグイン | キーマップを通さずにコマンドを実行する。権限判定フック (§6.1) を通る |
| `emergency_snapshot(doc: DocumentId) -> Option<DocSnapshot>` | Host (`take_snapshot_updates` が返した文書ごと) | 退避用の公開物を作る。dirty でない文書・読込中 (`Loading` / `Partial`。v0.4 の先行表示は `Loading` と同じく対象外) の文書・閉じた文書は `None` (スロットを空にする)。条件はこの 3 つだけ (03 §10.1・§11.2.1 の「公開」と同じ書き方)。標準入力から読んだ文書 (v0.4) は読み終えた時点で dirty なので対象になり、`DocSnapshot.sensitive` を常に立てる (03 §9.2.2)。「dirty でない」の例外: まだ名前を付けて保存していない標準入力の文書 (`--readonly` で開いて dirty でないもの) は対象 (v0.5 の M29。「保存を中止して終了」の退避も同じ対象。03 §10.1 の core の契約) |
| `state_dir_busy() -> bool` (v0.6 の M36。Issue #683 の `recovery_writing` を Issue #710 で広げた) | Host (「保存を中止して終了」の退避の前) | 状態ディレクトリに触れるジョブ (03 §9.7.1 の (b) の表) が終わっていないか。真なら、Host は緊急退避を代替の退避先に先に書く (§11.2.1 の「応答しない退避先」) |
| `take_clipboard(h: ClipboardHandleId) -> Option<ClipboardSource>` | Host (`Effect::SetClipboard` の実行時、§6.3) | ハンドルの中身 (Snapshot と範囲) を取り出す。`ClipboardSource` は `Send` で、Host が `bg` ワーカーで文字列化する (§9.1)。取り出した後のハンドルは無効。文字列化は `ClipboardSource::to_text` で行い、Host は変換の規則を持たない (v0.4 の M23 から、不正バイトのエスケープ文字を表記の文字列 `<0xNN>` にする規則を含む。03 §8.3.1。`ClipboardSource` は eve-core の型で、境界型ではない) |
| `report(r: HostReport)` | Host (起動時の診断は `Host::start` の `Editor::new` の直後。Host の作業の結果は `HostMsg::Report` を受けた `step` の中、§9.2) | Host が自分で行った処理のうち利用者に示す結果 (型は下記) を Message キュー (FR-505) に積む **唯一の口**。どの MessageKey で・いつ・何回示すか (例: `msg.clipboard.fallback` は同じ起動の中で最初の 1 回だけ、FR-205 AC-2) は core が決め、Host は文言を持たない。文書の状態は変えない |
| `set_caps(caps: Capabilities)` | Host (`Frontend::init` の後と `CapabilitiesChanged` のとき) | 端末の能力を渡す。キー表記もこれで作り直す |
| `set_keymap(keymap)` / `set_user_keymap(file: &KeymapFile) -> Vec<Diagnostic>` / `registry()` / `register(spec)` | Host (起動時のユーザーのキーマップ、07 §7)・テスト | キーマップとコマンドの登録 |
| ~~`notify_clipboard_fallback(reason: &str)`~~ | — | v0.2.0 の暫定の入口だった。v0.3 の M16 (STR-C2) で `report(HostReport::ClipboardFallback { reason })` に置き換えて消した |
| `swap_leftovers()` / `swap_recovered_leftovers()` | Host (正常終了) | 正常終了で消すスワップの一覧 (03 §10.2) |
| `state()` / `state_mut()` | Host・テスト | v0.2.0 の暫定の入口 (下の「v0.2.0 の実装との差」)。v0.3 の M14 で Host からの利用をなくす |
| `on_fs_event(ev: FsEvent)` (v0.5 の M33 の段 8) | Host (`HostMsg::Fs` を受けた `step` の中) | ファイル監視の知らせ (登録の結果と、監視しているディレクトリの変化) を受け、文書ごとの待ち合わせを始める (03 §9.5.1 の WATCH-3 / WATCH-4)。I/O はしない。待ち合わせの期限は `next_deadline` に入り、照合は期限の `tick` で `io` のジョブに積む |
| `on_service_message` (v1.L) | Host | 最初の利用者の版で足す |

```rust
// eve-core。Send + Sync。EmergencySnapshot のスロット (§11.2.1) に入れ、受信スレッドが Editor に触れずに読む
struct DocSnapshot {
    doc: DocumentId,
    snapshot: Snapshot,              // eve-text。O(1) clone
    format: TextFormat,              // encoding・BOM・default_eol・改行の混在・final_newline・不正バイトのエスケープの有無 (manifest の各キー)
    revision: Revision,
    saved_node_exists: bool,         // history.saved が Some か (保存点がある = ディスク上に保存済みの版がある)。復旧の案内に使う
    sensitive: bool,                 // 秘密ファイルパターン (正本は 07) に一致する、または標準入力から読んだ文書 (v0.4 の M25、03 §9.2.2)。manifest の sensitive (§11.2.1)
    path: Option<FsPath>,            // manifest の path / path_bytes。無題は None
    untitled_name: Option<String>,   // 無題の文書の表示名
}

// eve-core (#[non_exhaustive]。変種は最初の利用者の版で足す)。Host → core の報告 (Editor::report の引数)
enum HostReport {
    ClipboardFallback { reason: ClipboardFallbackReason }, // システムクリップボードを使えず内部レジスタに切り替えた (書込・取得の失敗、非対応、上限の超過、
                                                         // 取得の期限切れ、§6.3)。core は msg.clipboard.fallback を最初の 1 回だけ示し (FR-205 AC-2)、{reason} を
                                                         // ui.clipboard_reason.<key> の文言にする (UI の言語、NFR-603。v0.3 の M16 で ClipboardWriteFailed から改めた)
    ConfigDiagnostics(Vec<ConfigDiagnostic>),            // 起動時の設定の診断 (eve-config の型、07 §4.2)。core が msg.config.problem / problems に要約し、
                                                         // 最初の Frame の後に示す (07 §4.3)。「未対応」の情報診断を数えない規則も core が適用する
    StartupDiagnostics(Vec<StartupDiagnostic>),          // 起動を止めない引数・環境変数の診断 (起動を止めるものは stderr と終了コード 2、07 §18.3 / §18.4)。
                                                         // v0.1 は空の列でもよい (変種と型の中身は最初の利用者と同時に足す)
    IoJobStalled { job: JobId },                         // io ジョブが監視時間を超えた (§9.1、提案、OQ-179)。core が「応答のない I/O を待っている」ことを示す
}
enum ClipboardFallbackReason { ReadFailed, WriteFailed, TooLarge /*64 MiB 超、§6.3*/, Timeout /*取得の 2 秒*/, Ssh, NoDisplay, NoCommand /*Linux、05 §8.2*/ }
// eve-platform の ClipboardFailure (Unavailable / Unsupported / TooLarge / Failed) は提供者の結果。Host が提供者の理由 (unsupported_reason) と合わせて
// ClipboardFallbackReason にしてから報告する (文字列は渡さない)
```

- **`HostReport` と `HostMsg` の関係**: `HostMsg` (§9.2) は他のスレッドからメインの受信口に届くメッセージ、`HostReport` はメインスレッドの Host が Editor に渡す報告で、別の型にする。メインスレッドで分かる結果 (起動時の設定・引数の診断) は Host が `Editor::report` を直接呼ぶ。他のスレッドで分かる結果 (`bg` で文字列化してから `ClipboardProvider` に渡した書込の失敗、§6.3) は、その Host の作業が `HostMsg::Report(HostReport)` を受信口に送り、それを受けた `step` が `Editor::report` に渡す (ジョブの結果 `HostMsg::Job` と同じく、Editor の状態を変えるのはメインスレッドだけ)。frontend は `HostMsg::Report` を送らない。

**v0.2.0 の実装との差** (2026-11-05 に突き合わせた。上の表の名前と形は実装に合わせた。ここに残すのは、仕様の意図を残して v0.3 で実装を合わせるもの):

| 仕様 | v0.2.0 の実装 | 扱い |
|---|---|---|
| `new(ports, config, caps)` で設定を渡す | `new(ports: Ports, caps: Capabilities)`。設定・テーマ・言語・設定の出所・ログのパス・システムの文字コードは、Host が `state_mut()` の setter (`set_config`・`set_user_theme`・`set_locale`・`set_config_sources`・`set_log_path`・`set_system_encoding`) で後から渡す。最初の大きさも `handle_input(Resize)` ではなく `state_mut().set_viewport(cols, rows)` で渡す | v0.3 の M14 (STR-B3) で、`Editor` に起動時の設定をまとめて渡す入口 (`configure(StartupConfig)` の案) を足し、Host の `state_mut()` の利用 (8 か所) をなくす。そのとき本表を消し、上の `new` の行を実装に合わせる |
| `report(r: HostReport)` と `HostMsg::Report` | 無い (`HostReport` の型も無い)。クリップボードの失敗は `notify_clipboard_fallback(&str)`、起動時の設定の診断は `state_mut().report_config(file, &diagnostics)` で渡す。`StartupDiagnostics`・`IoJobStalled` は無い | v0.3 の M14 (STR-B3) で `report(HostReport)` を入れた (`Viewport`・`ConfigDiagnostics`)。M16 (STR-C2、`fix/`) でクリップボードの切り替えを `ClipboardFallback { reason }` にし、理由を文字列 (日本語の直書き、NFR-603 の不具合) でなく enum で渡すよう直した。`HostMsg::Report`・`StartupDiagnostics`・`IoJobStalled` は未実装 (クリップボードの書込の失敗は今は `HostMsg::ClipboardWriteFailed` で届く) |
| `Editor` の `pub` は表のメソッドだけ (§4.6) | `state()` / `state_mut()`・`open_document(Document)` (テスト用) も `pub`。eve-core の `editor/` の `pub fn` は 164 個 | v0.3 の M14 (STR-B3) で `pub(crate)` に下げる |


## 6. コマンド / アクション駆動設計

### 6.1 基本方針 ([ADR-0007](10-decisions.md#adr-0007-コマンド駆動設計))

すべての操作 (キー入力の結果、コマンドパレット、マウス、マクロ、AI ツール呼び出し、プラグイン、駆動 API) は **CommandInvocation** に正規化されて core で実行される。

```rust
// 擬似コード
struct CommandId(&'static str | Arc<str>);         // 例: "file.save", "cursor.move_left", "ai.propose_edit"
struct CommandInvocation { id: CommandId, args: Args, source: InvocationSource }
enum   InvocationSource { Keymap /*チョードを含む*/, Palette, Mouse /*v0.2*/, Macro, Cli, Ai{request}, Plugin{id}, External{client: ClientId} /*変種のみ予約。使うのは駆動 API の実装時 (v0.2 以降)*/ }

struct CommandSpec {
    id: CommandId,
    title: MessageKey,          // i18n キー (コマンドパレット表示)
    args: ArgSchema,            // 型付き引数の宣言 (int/IntOrLast (仮称。07 の `int|"$"`)/string/enum/pos/bool …)
    when: ContextExpr,          // 実行可能条件 例: "editor.focus && !doc.read_only"
    kind: CommandKind,          // Edit / Motion / Ui / File / External …(Undo・権限判定に使う)
    permission: Permission,     // 主体ごとの呼び出し可否 (§10.4)。必須項目
    handler: Handler,           // fn(&mut CommandCtx, Args) -> CommandResult
}

enum CommandResult { Done, Pending(JobId), Rejected(Reason) }

enum Permission {                   // CommandSpec.permission の値 = User 以外の主体 (External・AI・プラグイン) からの呼出し可否。User は常に全権
    None,                           // 外部から呼べない (07 カタログの perm 列の `-`。例: file.save)
    Read,                           // 読み取りだけ (`read`)
    Propose,                        // 結果が Proposal を経る (`propose`)
    Ui,                             // 通知・オーバーレイ等の UI 操作 (`ui`)
}                                   // 変種は 07 §11.6 の perm 列の値と 1 対 1。exec 等の段階を要するコマンドの変種は最初の利用者の版で足す
```

| `Permission` (07 の perm 列) | §10.4 の段階 | External の既定 (駆動 API の実装時、v0.2 以降) |
|---|---|---|
| `None` (`-`) | — (どの段階でも外部から呼べない) | 不可 |
| `Read` (`read`) | `read.visible` (`read.workspace` 等の広い読取は v1.X で変種を足す) | 可 (承認不要。除外は適用) |
| `Propose` (`propose`) | `edit.propose` | 可 |
| `Ui` (`ui`) | `ui` | 可 |
| (変種なし) | `edit.apply` / `exec` / `net` / `fs.mutate` | 常に拒否 (コマンドの値としては v0.x では使わない) |

- **権限判定フック** (ADR-0032 X20、確定): `CommandRegistry::execute(invocation)` は実行前に `(invocation.source, spec.permission)` を照合する。v0.1 の主体は「ユーザー (Keymap / Palette / Mouse / Macro / Cli)」だけで、フックは全コマンドを通る形で v0.1 から実装する。「External」(駆動 API・MCP の外部クライアント) は駆動 API の実装 (v0.2 以降、ADR-0039) と同時に足し、その既定は上の表のとおり (`Read` (`read.visible` は承認不要) / `Propose` / `Ui` 可、`None` (外部から呼べない: `file.save` など) は不可、`exec` / `net` / `edit.apply` は常に拒否。§10.4、06 §8.2)。各コマンドの `permission` の既定値 (FR-601 AC-2 の「既定値」) は **07 §11.6 の perm 列の値** である。AI・プラグインの主体は v1.L / v1.X で足すだけにする。

### 6.2 命名規約 (案)

- `<名前空間>.<動詞>[_<目的語>]`、小文字スネークケース。**名前空間の一覧は 07 §11.1 が正** (例: `file.*`, `edit.*`, `cursor.*`, `select.*`, `search.*`, `pane.*`, `ui.*`, `lang.*`, `ai.*`)。例: `file.save_as`, `edit.undo`, `cursor.move_left`, `pane.split_vertical`, `ui.palette_open`。
- 名前空間 `ext.<plugin_id>.*` は外部拡張用に予約。`internal.*` はパレット非表示。
- **ID は公開 API** (キーマップ設定・マクロ・AI ツール・駆動 API から参照される) なので一度公開した ID は互換性を維持し、廃止は別名 (alias) で移行する。互換性維持の義務は 1.0 から (OQ-44)。
- **CommandId カタログの正本は 07 の付録** (ADR-0025、確定)。カタログは ID・title (MessageKey)・kind・args・when・permission・既定キー・ヒント表示文脈を持つ。04 は「既定キー」列の設計を担い、03/05/06 は ID をカタログから引用するだけで独自 ID を作らない。**v0.1 で実装するコマンドだけを確定し、後続の版のコマンドは名前空間だけを予約する**。
- **設定キー名と既定値の正本は 07 §5**。03/04/05/06 が設定可能と書く項目は 07 §5 に載ったものだけが設定キーになる (載せないものは定数)。v0.1 の公開キーは 7 個 (一覧と個数の正本は 07 §5.0) とし、03 由来の多くの調整項目は定数にして後の版で公開する。
- 生成物 (`--list-commands` / `--dump-keymap` (CI 照合用の隠しオプション。v0.3)、`--dump-config` (v0.2)) はカタログ・スキーマから生成し、CI で仕様表と突合する。差分が出たら **どちらを直すか判断** する (生成物が自動的に仕様を上書きするのではない)。

### 6.3 コマンド・Transaction・Effect の関係

| コマンド種別 | 文書変更 | 出力 | 例 |
|---|---|---|---|
| Edit | Transaction を 1 つ以上生成 | 状態変化 | 挿入、削除、置換、インデント |
| Motion | なし (Selection のみ) | 状態変化 | カーソル移動、選択拡張 |
| Ui | なし | 状態変化 (overlay/panel) | パレットを開く、分割 |
| File / External | 必要に応じ | Job 起動 + Effect | 保存、再読込、外部フィルタ |
| Host 要求 | なし | `Effect` | 終了、クリップボード書込、ベル、URL を開く |

`Effect` は core が直接実行できない副作用 (frontend / OS に依存) の **要求** である。`eve-host` が `Frontend::apply_effect` に渡し、frontend が扱わない (`Unhandled`) ものは Host が実行する。結果が必要なものは `InputEvent` / `HostMsg` で core に返す。型は eve-view に置く (`Editor::drain_effects`、§5.4)。

```rust
// eve-view (#[non_exhaustive]。変種は最初の利用者の版で足す)
enum Effect {
    Quit { code: u8 /*終了コード (値の正本は 07 §18.4)*/, rescue: QuitRescue, stderr: Vec<StderrLine> },
        // Host が実行する (§9.2 の exit_normally)。順序: rescue の退避 → Frontend::restore → 置換中フラグの待ち (§9.6) → stderr の各行を出力 → exit。
        // stderr は端末の復元の後に出す行 (03 §9.7 (f))。core は文言を解決せず、MessageKey の名前と引数 (StderrLine) で渡し、Host が自分の定数表
        // (§12.2) から文言を引く (stderr.* は言語ファイルに無いので core は引けない、07 §17.1)。退避の結果の行 (stderr.recovery.*) も Host が同じ表から足す
    SetClipboard { content: ClipboardText /*下記*/, target: ClipboardTarget /*System | Primary*/ },
    RequestClipboard { token: ClipboardToken, target: ClipboardTarget }, // 応答は InputEvent::ClipboardContent { token, text }
    Bell,                           // frontend が扱う (視覚ベルの復帰の時間は Frontend::wake_after、§9.2。表現は 04 §6.9)
    OpenUrl { url: String },        // 利用者の操作に起因する場合だけ出す (05 §13.6)。最初の利用者の版で使う
    Suspend,                        // Unix のジョブ制御 (v0.2、05 §11.3)
}
enum QuitRescue {
    None,                           // 通常の終了 (FR-107 の確認を経ている)
    DirtyDocuments,                 // 「保存を中止して終了」(§9.6、03 §9.7 (f))。Host が exit の前に EmergencySnapshot の文書 (緊急退避の
                                    // 対象。dirty な文書と、まだ名前を付けて保存していない標準入力の文書 (v0.5 の M29)) を
                                    // 緊急退避と同じ書き手・形式で退避する (manifest の reason = "quit_aborted_save"。§11.2.1 の「1 回だけ」の規則に従う)
}
struct StderrLine {                 // 端末の復元の後に stderr へ出す 1 行の指定
    key: String,                    // MessageKey の名前 (stderr.* のみ。例 "stderr.quit_abort.moved_to_backup"。目録は 04 §15.2)
    args: Vec<(String, String)>,    // プレースホルダの名前と値。パスは core が表示用パスにしてから入れる (§4.4 の変換)
}
struct ClipboardToken(u64);         // RequestClipboard ごとに core が採番する。次の RequestClipboard を出したときだけ、古い token の応答を捨てる
```

- **stderr の文言の解決**: `stderr.*` / `panic.*` の文言は言語ファイルに入れず eve-host の定数表に置く (07 §17.1。パニックの経路で言語ファイルを引かないため) ので、`Effect::Quit.stderr` の行も Host が定数表から解決する。Host は `StderrLine.key` を表で引き、`args` をプレースホルダに入れて出力する。表に無いキーはキー名と引数をそのまま 1 行に出す (欠落を CI で検出するので開発中のビルドのための経路、07 §17.3)。**v0.2 の英日併記** (OQ-67) もこの経路で作る: Host は 1 つの `StderrLine` について英語 (ASCII) の行と日本語の行を定数表から引いて続けて出す。core は言語を知らずに済み、`Effect` の形は変わらない。

端末のタイトルは Effect にしない: core は `Frame.title` (§8.2) に入れ、frontend は前回の描画と変わったときだけ端末に出す (TUI は OSC 0/2、04 §3.1)。タイトルの経路はこの 1 本とする。

**クリップボード (ADR-0021、確定)**: クリップボードは **Effect 経路のみ** とし、core に Port として注入しない。

```rust
// eve-view (serde 可能。eve-text の型を参照しない、§12.2)
enum ClipboardText {
    Inline(String),                 // 小さい選択 (64 KiB 未満) は core が文字列化して直接入れる
    Handle(ClipboardHandleId),      // 大きい選択。中身 (文書の Snapshot と範囲) は eve-core の Editor が持つ表にあり、
}                                   // Host が Editor::take_clipboard(id) で取り出す (§5.4)。ID はプロセス内でだけ意味を持つ
```

駆動 API (§10.5) の `editor/effects` 通知では、Host が `Handle` を文字列化 (中身のテキストに解決) して `Inline` として送る。ハンドルの ID をプロセスの外に出さない。

| 段 | 内容 |
|---|---|
| 書込 | core → `Effect::SetClipboard{content: ClipboardText, target: System \| Primary}` → Host が `Handle` なら `Editor::take_clipboard` で中身を取り出して **`bg` ワーカーで文字列化** し (`HostTasks::spawn_host_task`、§4.4 / §9.1) `ClipboardProvider` (eve-platform) に渡す。システムクリップボードへの上限 (64 MiB。v0.1 は定数で、設定キーの公開時期は 07 §5) を超えたら内部レジスタだけに入れて通知する。失敗または非対応なら eve-tui が OSC 52 を書く (v0.2。Capabilities.osc52_write、上限 100,000 bytes は 07)。内部レジスタには core が常に保存する (FR-205 のフォールバック。v0.1 はこれだけ)。**通知の経路**: 上限の超過と、`ClipboardProvider` の失敗・非対応 (OSC 52 でも書けなかったとき) は、Host が `HostReport::ClipboardWriteFailed { reason }` にして core に渡す (`bg` の作業からは `HostMsg::Report` で受信口へ送り、`step` が `Editor::report` を呼ぶ、§5.4)。メッセージ (`msg.clipboard.fallback` 等) と、出すのを最初の 1 回に限る判断は core が行う |
| 読込 | core → `Effect::RequestClipboard{token, target}` → Host が **使い捨てのスレッドで** 取得 (X11/Wayland は数百 ms ブロックし得る。所有者ウィンドウのスレッドとは別、§9.1) → `InputEvent::ClipboardContent{token, text: Option<String>}` で返す。読取は `try_reserve` で確保し、失敗したら `None` + メッセージ (§11.2.2)。`None` なら core は内部レジスタを使う。v0.4 の M23 から、core は届いた文字列と内部レジスタの文字列を、両側の改行を同じに正規化してから比べ、一致して挿入先の `escape_encoding` がコピー元と同じなら内部レジスタの内容 (エスケープ文字のまま) を入れる。システムのクリップボードへの書込が失敗・上限超過だった後は、届いた文字列を見ずに内部レジスタを使う (03 §8.3.1。境界型は変えない)。待機中も入力は受け付ける。貼り付け先は応答が届いた時点 (到着時) の発行 View の Selection で、要求時の Selection は保存しない。token が古くなって応答を捨てるのは、次の `RequestClipboard` を出したときだけ (待つ間の編集・移動・検索では古くならない。03 §12.6) |
| 実装 | 確定 (ユーザー回答、OQ-111): OS 付属の手段で実装し、専用ライブラリを使わない。v0.1 は Windows (windows-sys の Win32 API を直接) だけ。macOS (`/usr/bin/pbcopy` / `/usr/bin/pbpaste`) と Linux (OSC 52 + 内部レジスタ + `/usr/bin` 配下の `wl-copy` / `wl-paste` / `xclip` / `xsel`。root しか書けないディレクトリに限って検出) は macOS / Linux を出荷する版。S-14 で成り立たない環境があれば arboard (feature 最小) を退路とする |
| 初期化 | 起動経路では行わず、**初回の Set/Request 時に別スレッドで遅延初期化** する (NFR-101)。Windows のセッション終了通知用の隠しウィンドウ (v0.2) はクリップボードと無関係に起動時に作る (§11.2.1)。クリップボードの所有者ウィンドウにはその隠しウィンドウを使ってよい (05 §8.2) |
| 実装詳細 | プロバイダの選択順・外部コマンドの扱いは 05 §8 |

### 6.4 when コンテキスト

キーマップ・パレット・ヒントの有効判定に共通の述語を使う (VS Code の when 句に類似)。コンテキスト変数は core が公開する固定集合とし、**変数名と式の書式の正本は [07 §7.3](07-config-extensibility.md)** (例: `editor.focus`, `overlay.active == "palette"`, `doc.read_only`, `doc.language == "rust"`, `selection.empty`)。v0.1 は定義済み変数の論理積 (`&&`)・否定 (`!`)・文字列の等価比較 (`==` / `!=`) を評価する (例: `!doc.read_only`、`overlay.active != ""`、`frontend == "tui"`。07 §7.3 / §11.6)。`||`・括弧・`=~` を含む完全な式の構文解析はユーザーキーマップと同時 (v0.2 以降) に入れる (書式は v0.1 で確定)。

### 6.5 利点とトレードオフ

| 観点 | 利点 | コスト / リスク | 緩和 |
|---|---|---|---|
| AI / マクロ / プラグイン / 駆動 API | 同じ ID と権限モデルで呼べる | 権限設計が必要 | `permission` を CommandSpec 必須項目にし、判定フックを v0.1 から持つ |
| テスト | コマンド列の再生で再現テスト。シナリオ DSL がコマンドを直接書ける | — | — |
| 性能 | — | 文字挿入ごとの動的ディスパッチ・引数の動的型 | 高頻度コマンド (挿入・移動) は内部で型付き enum の高速経路を持ち、ID 経由の呼び出しはそこへ委譲 |
| 型安全 | — | 文字列 ID の誤記 | 組込みコマンドは定数で定義し、設定読込時に未知 ID を警告 |

## 7. 入力抽象 (Key / Mouse / Text / IME)

### 7.1 InputEvent (eve-view)

```rust
#[non_exhaustive]
enum InputEvent {
    Key(KeyEvent),                  // 修飾付きキー (ショートカット判定用)
    Text(String),                   // 確定済みテキスト入力 (IME 確定、通常の文字入力)。入力スレッドが連続分を集約 (上限 64 KiB)
    Paste(String),                  // ブラケットペースト
    Mouse(MouseEvent),              // 位置は「Frame 内のセル座標」 + ヒット対象 (TUI は v0.2 から)。編集面 (ペインの本文) の中だけ
    ChromeMouse(ChromeMouseEvent),  // v0.5 (M30): core が意味を持つクローム (ペインの見出し・タブ) のマウス。下の §7.3
    Resize { cols: u16, rows: u16 },  // Window の編集面サイズ (セル単位)。検索バーと (v0.5 の) タブラインの行、(v0.6 の) パネルの列を含む (core が引く)
    Focus(bool),
    ClipboardContent { token: ClipboardToken, text: Option<String> }, // RequestClipboard の応答 (§6.3)
    CapabilitiesChanged(Capabilities),                  // 実行中に判明・変化した能力 (拡張キーの検出 等)。色深度は起動時に 1 回だけ判定し、この経路では変えない (04 §5)
}
// 宛先 Window は引数で渡す: Editor::handle_input(window: WindowId, ev: InputEvent)
struct KeyEvent { code: KeyCode, mods: Modifiers /*Ctrl|Alt|Shift|Super*/, kind: Press|Repeat|Release }
```

- **Key と Text を分ける**: 「キー押下」と「生成された文字」を別イベントにする (IME 確定はキー押下と無関係に届く)。TUI では修飾なしの印字可能文字は `Text` に正規化する (eve-tui の責務)。
- **Release は core に渡さない**。Windows は自前の `ReadConsoleInputW` ループが KeyUp (Release) も受け取るが、frontend が捨てる。型には残す。
- **Text の集約 (生産側の規則、ADR-0031)**: 入力スレッドは連続する Text を 1 メッセージ (上限 64 KiB) にまとめて送る。Windows ではブラケットペーストを使わず貼り付けが個別キーとして届く (バースト検出で合成する、04 §6.6、OQ-33) ので、受信口に 1,000 万個のイベントが積まれることを防ぐ。S-07 の結果によらず v0.1 で入れる。
- **貼り付けの安全**: `Paste` の本文、および個別キーのバーストとして届いた貼り付けの中の制御文字 (例 0x13) は **コマンドとして解釈せず文字として扱う** (内容による操作実行の禁止、NFR-502 の精神)。
- **貼り付けの改行**: 改行の正規化は **core の貼り付けの入口 1 か所** で行い、`\r\n`・単独の `\r`・単独の `\n` をそれぞれ 1 つの `default_eol` に置き換える (03 §8.4)。`Paste`、`ClipboardContent` (システムクリップボード)、内部レジスタのどの経路も同じ処理を通る。frontend の `\r\n` / `\r` → `\n` の前処理は任意 (結果は変わらない)。

**Capabilities (骨格の正本)**: frontend の差を core に伝える唯一の手段。型は eve-view、TUI での判定方法は 04/05。

```rust
#[non_exhaustive]                   // struct への付与は C3 から (v0.1 は付けない。§8.4、提案、OQ-177)
struct Capabilities {
    color_depth: ColorDepth,        // Mono | Ansi16 | Ansi256 | TrueColor。TUI は起動時に環境変数だけで判定 (04 §5)、実行中は変えない
    mouse: bool,
    enhanced_keys: bool,            // kitty keyboard protocol 等で修飾が区別可能 (起動時は false、イベント形式から判明したら CapabilitiesChanged。Windows で真にするかは S-07 の後に決める)
    osc52_write: bool,              // (下の OQ-192 の段落の例外。v0.2.0 の実装では Host が OSC 52 の方針に読む、STR-C6)
    // bracketed_paste・focus_events・sync_output・clipboard_read は v0.2.0 の実装に無い (下の OQ-192 の提案どおり、core が読まない項目を置かない)
    can_suspend: bool,              // Unix ジョブ制御
    dark_mode: Option<bool>,        // 端末背景の明暗のヒント。v0.1 は常に None (v0.2 で COLORFGBG から埋める案、OQ-124)
    ascii_only: bool,               // 罫線・記号を ASCII に限定 (曖昧幅 2、または Windows Terminal でないと推定したとき (WT_SESSION が無い・TERM_PROGRAM がある) は自動で縮退する。
                                    // 色深度の判定の順位とは独立に判定する、04 §3.7 の A1 / A2)
    screen_reader: bool,            // 読み上げ配慮モード
    ambiguous_width_hint: Option<u8>, // 端末種別からの曖昧幅の推定 (設定が優先)
    min_surface: CellSize,          // frontend が描ける最小の端末サイズ (TUI の値は 04)。core は ChromeTexts.too_small の引数に使うだけ
    intercepted_keys: Vec<KeyStroke>, // 端末が横取りして届かない既定キー (eve-tui が 04 §7.3a の表と端末種別から埋める。不明な端末は空)。
                                      // core はヒントと `{key:…}` の表記の解決 (届く割当を選ぶ、07 §17.2) に使う
}
// 初期値: Editor::set_caps(caps) (§5.4。Frontend::init の後)。以降の変化: InputEvent::CapabilitiesChanged。
```

フィールドの追加は後方互換 (未知は既定値) とし、各文書は独自フィールドを定義せず本骨格への追加を本書に依頼する ([§8.4](#84-境界型の契約と凍結段階) の手続き)。

**端末の概念を境界型から外す (提案、OQ-192)**: `Capabilities` は「core が読むもの」だけにする。core が読まない項目 (`sync_output` / `osc52_write` / `bracketed_paste` / `focus_events`) は frontend の内部状態にして、`Capabilities` から外す (使うのは eve-tui の描画・OSC 52 の書込・入力の正規化だけで、core と Host の判断に入らない。境界型に置くと、端末にしか意味の無い項目のために C2 以降の契約を変える手続きが要る)。`can_suspend` は when 句 (`caps.can_suspend`、07 §7.3 / §11.6 の `app.suspend`) で core が読むので残す。同じ考えで、緊急の端末復元に渡す `SavedTermMode` (§9.2) は、`{ input: u32, output: u32 }` の形をやめて **不透明なバイト列** (`SavedTermMode(Box<[u8]>)`) にする: eve-tui が OS の値を詰め、eve-platform の `emergency_restore` だけが解釈する。Unix の termios も同じ型で運べ、eve-view に OS ごとの形を持たない。外した項目を参照する文 (§6.3 の `Capabilities.osc52_write`、§9.5 手順 4 の `bracketed_paste` を false にして知らせる規則、04 / 05 の該当箇所) は、この提案の確定と同時に「frontend の内部状態」に書き換える。

- **端末の癖は frontend で吸収**: Ctrl+H ⇔ Backspace、Ctrl+I ⇔ Tab、Alt ⇔ ESC 前置、拡張キーボードプロトコルの有無などは eve-tui が正規化し、core は「正規化済みのキー」だけを見る。
- **IME (TUI)**: 端末が IME を処理し、確定文字列のみが届く。eve-tui はハードウェアカーソルを入力の行き先に置く (候補ウィンドウ位置の追従、FR-605): 編集面にフォーカスがあれば core が Frame に入れた `primary_cursor`、入力欄 (オーバーレイ・検索バー) にフォーカスがあれば、eve-tui が配置した欄の位置と `InputFieldModel` の幅付きセル列から求めた位置 (§8.2)。前編集文字列のインライン表示は端末次第で、evoeditor 側では制御しない。

### 7.2 キーマップ解決は core で行う

キーマップ解決を frontend ではなく core に置く理由: キーマップの挙動を frontend の実装に依存させず、ヘッドレスのテスト・駆動 API でも同じ解決を通すため。ショートカット表示 (ヒント・パレット) も core のキーマップから逆引きする (`Query` の逆引きは v0.1 では変種名の予約のみ、ADR-0039)。

**本節が解決意味論の正本** (ADR-0022 / OQ-26、確定 (ユーザー回答))。04 は既定キー割当と端末上の癖、07 はキーマップの **書式** (キー表記・配列値・when・層の宣言方法)、09 はその性質テストを書き、意味論を再定義しない。

```
InputEvent::Key  ─▶ KeymapResolver (core)
                     ├─ (1) アクティブ層を優先順に列挙 (when で有効なもの)
                     │      overlay 固有 > モード (将来 Vim 等) > ワークスペース > ユーザー > 既定
                     ├─ (2) 保留中シーケンス + 今回のキー で照合
                     │      完全一致のみ          → CommandInvocation を実行、保留クリア
                     │      プレフィックスのみ    → 保留 (無期限)。Esc で取消、ヒントバーに続きの候補
                     │      完全一致かつプレフィックス (曖昧) → 層が chord_timeout_ms を宣言していれば
                     │                               deadline 後に完全一致側を実行。宣言がなければ既定キーマップでは設計エラー
                     │                               (作らない)、ユーザー設定で生じたらチョードが勝ち保留する (K3)
                     │      Esc (保留中)         → 他のどの層より先に保留だけを取り消す (K2)。未割当の通知は出さない
                     │      不一致 (保留中)      → 保留を破棄し「未割当」通知。今回のキーは捨てる
                     └─ (3) 不一致 (保留なし) → 修飾なし印字可能なら Text と同じ扱い / それ以外は無視 + 未割当通知 (情報)
InputEvent::Text ─▶ チョード保留中、または captures_text を宣言した層 (v0.1 は組込みの dialog 層) があれば、
                     単一書記素の Text を Key{Char(c)} として (1)(2) で先に照合
                     (複数書記素の Text: 保留中は先頭の書記素だけを照合に使う / dialog はすべて捨てる。K1)
                     一致しなければ: 確認ダイアログなら捨てる / 入力欄 (overlay・検索バー) にフォーカスがあればその欄へ / edit.insert_text
```

| 規則 | 内容 | 理由 |
|---|---|---|
| K1 Text の扱い | `Text` は **既定ではキーマップを通らない**。層が `captures_text = true` を宣言した場合 (Vim 風 Normal モード等) のみ、単一書記素の `Text` を `Key{Char}` として照合する。`insert_on_unbound_printable` のような設定は不要。**例外 (v0.1 から)**: (a) チョードの保留中 (K2) は、単一書記素の `Text` を `Key{Char(c)}` として照合する (`Ctrl+K S` の 2 打目の `s` は端末から `Text("s")` で届くため)。(b) 組込みの dialog 層 (確認ダイアログ) は `captures_text` を宣言する層とし、単一書記素の `Text` を選択肢のアクセラレータ (`Choice.key`、大小を区別せず、全角英字は半角に畳む) と照合して `ui.dialog_choose { choice }` を実行する。一致しない文字は捨てる (ユーザー層の `captures_text` は v0.5)。非同期に開いた確認の待ちの間は、一致する文字も捨てる (v0.6 の M36、04 §8.3.1 の CFW-3)。**(a) は (b) より先**: 確認ダイアログでもチョードの保留中は、単一書記素の `Text` を保留の続きとして照合し、アクセラレータにしない (2 打目の文字で選択肢が選ばれないように。v0.5 の M29、PR #600 のレビュー)。保留中の照合では、大文字で小文字が 1 文字に決まる文字を `shift+小文字` にする (設定の `A` / `shift+a` の正準化 (07 §7.2) と同じ)。**複数書記素の `Text` と `Paste` の扱い (提案、OQ-180)**: 保留中は `Text` の先頭の書記素だけを照合に使う。保留中は、先頭が一致して実行・保留継続・不一致のいずれになっても、残りの書記素は **捨てる** (チョードの 2 打目に続く文字が本文に混ざる事故を避ける。IME 確定や高速タイプで 1 打目と 2 打目が 1 つの `Text` に合体して届く場合も、先頭 1 書記素を 2 打目として扱うのでチョードは成立し、残りが失われる点は既知の制約)。dialog では複数書記素の `Text` と `Paste` を **すべて捨てる** (先頭の書記素も照合に使わない。貼り付けの内容でダイアログの選択肢が実行されないようにする)。単一書記素の `Text` だけがアクセラレータ照合の対象 | 既定で文字入力がキーマップに奪われる事故 (「`a` を割り当てたら入力できない」) を構造的に防ぐ。Vim 層への拡張性も保つ |
| K2 純プレフィックス | タイムアウトしない (無期限保留)。`Esc` で取消。**保留中の `Esc` は、他のどの層 (オーバーレイを閉じる処理を含む) よりも先に保留だけを取り消し、「未割当」の通知は出さない** (オーバーレイ上でチョードを始めて `Esc` を押しても、オーバーレイは閉じない。もう一度 `Esc` を押すとオーバーレイが閉じる。04 §7.5 の優先順の先頭)。保留中はヒントバー/which-key (v0.2) に続きを表示 | 初心者・運動機能への配慮。時間制限で操作が失敗しない |
| K3 曖昧 | 「完全一致かつプレフィックス」は層が `chord_timeout_ms` (07) を宣言した場合のみ許し、deadline (Clock 由来) で完全一致側を実行。既定キーマップには作らない。ユーザー設定で生じたら警告 + チョード優先 (07 §7.6)。**v0.5 の M29 の実装**: 層と、同時に参照されるコンテキスト (07 §7.1 の参照順のどれかに両方が入る組) をまたいで、押した列を真のプレフィックスに持つ有効な割当 (`when` が真で `"none"` でなく、上の層の同じ列に遮蔽されていないもの) が 1 つでもあれば、完全一致の割当より先に保留する (層の優先に依らない)。`"none"` で解除したチョードは保留の理由にならず、押し切ると「未割当」と同じ (文字を本文に入れない) | タイムアウト依存を Vim 層等の明示 opt-in に限定 |
| K4 同一層・同一キー | 配列値は先頭から順に when が真の最初を採用 (先勝ち)。別々の定義行が同じキーを定義した場合は後勝ち + 情報診断 | 07 §7.1 の配列書式と 04 §7.5 の上書きを両立 |
| K5 層の優先 | overlay 固有 > モード > ワークスペース > ユーザー > 既定。ワークスペース層は追加のみで既存割当を上書きできない (OQ-35。確定 (ユーザー回答、2026-11-20))。各層の中で参照するコンテキスト (`global` / `editor` / `search` / `prompt` / `palette` / `list` / `dialog` / `help`) とその参照順の正本は 07 §7.1。`Frame.focus` (§8.2) が `SearchBar` のときのコンテキストは `search`、確認ダイアログは `dialog` だけを参照する (モーダル) | 高い層ほど文脈が具体的 |
| K6 修飾 `mod` | キーマップ書式に主修飾 `mod` を置き、正準化時に解決する: TUI (全 OS) = `ctrl`。既定キーマップは `mod+s` 等で書く。表示は解決後の名前 (確定 (ユーザー回答)、OQ-29) | 主修飾の解決を 1 箇所にまとめ、キーマップの書き方を固定する |
| K7 Release | core は Release を受け取らない (§7.1) | 端末差の吸収 |
| K8 区別困難キー | Ctrl+H/Backspace、Ctrl+I/Tab 等は eve-tui が正規化してから渡す。core は Capabilities.enhanced_keys を見て、区別できないキーにしか割り当てられていない Must 操作がないことを検査できる (FR-606、09 の到達性検査) | 端末の癖を core に持ち込まない |

- **実装範囲 (v0.1)**: 意味論は上表のとおり変えないが、v0.1 で実装するのは組込みキーマップと `Ctrl+K` プレフィックス (K2 と Esc 取消) まで (ユーザー定義のチョードと K3 のチョード優先は v0.5 の M29 で入れた。`chord_timeout_ms` を宣言する層 (Vim 層、Could) はまだ無い)。層の宣言 (`captures_text` / `chord_timeout_ms`)・重複の診断・ユーザー層はユーザーキーマップと同時に入れる (単一キー v0.2、チョード v0.5)。利用者の設定がないうちは衝突が起きないため。v0.1 は設定の `[keys]` (`keys.preset` を含む)・`[keys.*]` (ユーザー層) と `keymap.toml` を読まず、書いてあれば「このバージョンでは未対応」の情報診断を出す (`keys.preset` も v0.2。07 §5.7 / §7.1、ADR-0039)。
- **既定キーマップの格納**: 既定キーマップは Rust の定数表 (ビルド時生成) とし、起動時に TOML を解析しない (NFR-101)。TOML は `--dump-keymap` の出力形式に留める。

### 7.3 マウス

frontend はセル座標を **Frame のヒットマップ** (各 Pane の矩形・行→文書位置の対応) を使って `(ViewId, 表示行, 表示列)` などのヒット対象に変換して渡す。座標→文書位置の確定 (折り返し・タブ・全角を考慮) は core が行う。TUI のマウス (FR-307) は v0.2 (v0.1 はマウスを取得せず、端末の選択とスクロールをそのまま使えるようにする、OQ-63)。**v0.2 で決めた型は 03 §5.8.1**: `MouseEvent { kind, mods, at: MouseAt { view, row, col } }` (編集面の左上を原点とするセル。ボタン押下中は面の外も渡す)。`HitMap` は v0.2 では型もフィールドも置かず (`PaneFrame.hit` は §8.2 で注記した将来の追加)、TUI は `PaneFrame.rect` と `gutter_width` で (セル → `MouseAt`) を作る。複数ペイン (v0.5) でも `HitMap` は作らず、TUI が各ペインの `rect` で押した位置のペインを決める (03 §5.8.1)。

**編集面の外のマウス (v0.5 の M30)**: TUI は、自分が置いたクローム・オーバーレイと、Frame のとおりに置いたパネルを先に判定し、そのうち core が意味を持つもの (ペインの見出し・タブライン (FR-510) のタブ) だけを `ChromeMouse` で渡す。ステータスバー・ヒントバーの項目、区切り、パネルは v0.5 では渡さない (渡すときは、その版で `ChromeTarget` に変種を足す)。**パネルは v0.6 の M41 で渡す** (`ChromeTarget::PanelRow` / `Panel`。行は番号でなく ID で指す。境の上の操作は渡さない。§8.2.1 の PNL-7 / PNL-12)。どのクリックで何をするか (フォーカスを移す・文書を表示する) は core が決める (03 §9.9 の PANE-7)。

```rust
// eve-view (v0.5 の M30 で足す。追加だけ、C2)
struct ChromeMouseEvent { kind: MouseKind, mods: Modifiers, target: ChromeTarget,
                         row: i32, col: i32 /*対象の矩形 (見出しの rect・タブ) の左上が原点のセル。MouseAt と同じく i32 (後の版のドラッグの捕捉で面の外も渡す)*/ }
#[non_exhaustive]
enum ChromeTarget {
    PaneBar { view: ViewId },        // ペインの見出し (PaneFrame.bar)。ペインは表示中の View で指す (03 §9.9 の PANE-7 (g))。FR-509 の PR で足す
    Tab { doc: DocumentId },         // タブラインのタブ (TabItem.doc)。FR-510 の PR (M32 の段 1) で足した
    PanelRow { panel: PanelId, row: PanelRowId },  // v0.6 の M41 で足す: パネルの行の上 (§8.2.1)
    Panel { panel: PanelId },        // v0.6 の M41 で足す: パネルの見出し・行の無い所 (境の上は含まない。§8.2.1)
}
```

## 8. 状態と描画の分離 (ViewModel)

### 8.1 方針 ([ADR-0008](10-decisions.md#adr-0008-viewmodel-による描画分離))

**テキスト領域はレイアウト済み、UI 部品は意味的モデル** のハイブリッドとする。

| 領域 | core が出すもの | frontend の自由度 | 理由 |
|---|---|---|---|
| 編集テキスト領域 (Pane) | **セルグリッドにレイアウト済み** の行 (折り返し・タブ展開・全角幅・水平スクロール適用後) + スタイル付きスパン + カーソル/選択位置 + ガター | 描画方法のみ (フォント、背景、カーソル形状アニメ等) | 折り返しや幅計算を frontend 側で二重実装すると core と挙動が食い違う。カーソル移動 (上下移動の目標列) とレイアウトが不可分 |
| ステータスバー・ヒントバー・検索バー | 項目の意味的リスト。文言は長い形と短い形を core が解決済みで入れ、幅も core が計算し、優先度を付ける (§8.2 の `StatusItem` / `HintItem` / `SearchBarModel`) | 配置・装飾、どの項目を落とすか・短い形に替えるか (優先度の順) は自由。文言は作らない | 画面幅に応じた省略は frontend が決める。frontend は言語ファイルを持たない |
| オーバーレイ (パレット、ファインダ、確認ダイアログ、補完、AI 差分承認) | 意味的モデル (`List{query, items, selected}`, `Confirm{message, choices}` 等) + 推奨アンカー | 位置・見た目は自由 | frontend が画面の大きさに合わせて配置できる |
| パネル (v0.6 の M41 のファイルツリーから。検索結果・AI チャットは後の版) | 意味的モデル (`PanelBody` の Tree。List / Log / Chat は後の版) + **置く側と、編集面から取るセル数** (`side`・`extent`。core が決め、編集面から引く。§8.2.1) | 見出し・境・記号・字下げの描き方と名前の省略だけ。大きさと隠す判断はしない | 出し入れで編集面の列が変わる。ペインの最小と折り返しは core が持つので、core が引けば `Resize` の往復が要らず、TUI とヘッドレスで同じ列になる (タブライン・検索バーと同じ形。v0.6 の M37 で「配置は frontend」から改めた) |
| メッセージ行 | `MessageModel` (現在のメッセージ、未読件数) | 配置 (TUI はクローム 1 行) | FR-505 |

### 8.2 Frame の構造 (擬似コード)

```rust
// eve-view。#[non_exhaustive] の付け方は §8.4 (enum は v0.1 から、struct は C3 から。提案、OQ-177)。
pub const CONTRACT_VERSION: u32 = /* §8.4 */;
struct Frame {
    window: WindowId,
    size: CellSize,                         // 編集面全体 (cols, rows)。検索バーと (v0.5 の) タブラインの行、(v0.6 の) パネルの列を引いた後
    panes: Vec<PaneFrame>,                  // レイアウト済み。v0.5: レイアウトの木の葉の順 (03 §9.9 の PANE-10)
    dividers: Vec<Divider>,                 // v0.5 (M30、FR-509): ペインの間の区切り (core が確保する)。ペインが 1 つのときは空
    tab_line: Option<TabLineModel>,         // v0.5 (M32 の段 1、FR-510 の PR で足した): タブライン。出すときだけ Some。frontend が画面の最上行に置く
    status: StatusModel, hints: HintModel,
    messages: MessageModel,                 // { current: Option<Message{level, text: CellText, hint: Option<CellText>}>, unread: u16 } (FR-505)
    search: Option<SearchBarModel>,         // 検索バー (クロームとして描く。04 §8.4)。表示中だけ Some
    overlays: Vec<OverlayModel>,            // 前面順
    panels: Vec<PanelModel>,                // v0.6 の M41 (FR-126 ファイルツリー) で足す。型・不変条件・置き方は §8.2.1。空なら v0.5 と同じ。
                                            // 置き場所は編集面の外で、レイアウトの木はパネルを除いた編集面に置く (04 §3.4 (h))
    focus: FocusTarget,                     // 入力の行き先: Pane(ViewId) | Overlay(usize /*overlays の添字*/) | SearchBar。
                                            // v0.5: Pane はフォーカスのペインの表示中の View。Panel(PanelId) はパネルと同じ版 (v0.6 の M41) で足す (§8.2.1 の PNL-8)
    primary_cursor: Option<CursorPlacement>,// 編集面にフォーカスがあるときだけ Some: ハードウェアカーソル / IME 候補窓の位置 (編集面のセル矩形) と形状。
                                            // 編集面の左上が原点 (フォーカスのペインの rect の位置を足す。03 §9.9 の PANE-10)。v0.4 までの「Frame 全体の座標」と同じ
                                            // (編集面が画面の最上行から始まるため)。v0.5 でタブラインを編集面の上に出すときは、PaneFrame.rect・bar・Divider・
                                            // primary_cursor のどれも編集面の座標のままで、frontend が編集面を置いた位置 (タブラインの下) を足して出力する。
                                            // 入力欄 (オーバーレイ・検索バー) にフォーカスがあるときは None で、frontend が欄の配置と InputFieldModel から求める。
                                            // v0.6 のパネルにフォーカスがあるときも None。パネルを左に置く間は、frontend がその列も足す (§8.2.1 の PNL-11)
    title: String,                          // 端末タイトル。内容規約は 04 §3.1。タイトルの経路はこれだけ (Effect にしない、§6.3)
    texts: ChromeTexts,                     // frontend が自分の判断で出す場面の、core が解決済みの文言
    hint_bar: bool,                         // ヒントバーを出すか (ui.hint_bar / ui.toggle_hint_bar)
    which_key: Option<WhichKeyModel>,       // チョードの続きの候補 (v0.2、04 §7.4)。WhichKeyModel { prefix: Vec<KeyStroke>, items: Vec<WhichKeyItem { key, text, more }> }
    roles: Arc<RoleStyles>,                 // 解決済みのロールの Style 表 (frontend がクロームを描くときに引く)
    // dirty: Option<DirtyMask>             // 未実装 (型も置かない)。frontend はセル差分で足りる。要るようになったら C2 の追加で入れる
}
struct ChromeTexts { too_small: CellText /*ui.too_small。端末が frontend の描ける最小より小さいときに frontend が出す。{cols}x{rows} は Capabilities.min_surface*/ }
// ── クローム・オーバーレイの文字列 (幅は core が計算済み。frontend は幅関数を持たない) ──
struct CellText { spans: Vec<Span>, width: u16 /*Σ spans.width*/, cut: CutPolicy /*Never | End | Middle: 切り詰めてよい位置*/ }
                                            // cut が Never 以外なら 1 書記素 = 1 Span で渡す (frontend が書記素の途中で切らずに `…` を入れられる)
                                            // frontend 自身が足す装飾記号 (`…` `‹` `›` 等) の幅だけは frontend の定数表で持つ (曖昧幅の記号は FrontendConfig.ambiguous_width に従う。04)
struct InputFieldModel { cells: Vec<Span> /*1 書記素 = 1 Span (無害化済み・幅付き)。カーソルを含む最大 1,024 書記素の窓*/,
                         first: usize /*cells[0] の欄内の書記素番号*/, len: usize /*欄全体の書記素数*/,
                         cursor: usize /*欄内の書記素番号*/, selection: Option<Range<usize>>, placeholder: Option<CellText> }
                                            // カーソルのセル位置 = Σ cells[..cursor - first].width。横スクロール (‹ / ›) も幅の足し算で行う
struct SearchBarModel { label: CellText /*解決済みの見出し*/, input: InputFieldModel, case: CaseMode /*Smart | Sensitive | Insensitive*/, case_on: bool /*今の照合が大小を区別するか*/,
                        regex: bool /*v0.2*/, whole_word: bool /*v0.2*/, in_selection: bool /*選択範囲内の検索 (v0.2)*/,
                        error: Option<CellText> /*正規表現の構文エラー等*/,
                        count_text: Option<CellText> /*件数の表示文言 (ui.search.count.*、解決済み)。件数の状態 (下の SearchCount) は eve-core が持ち、境界には文言だけを渡す*/,
                        replace: Option<ReplaceRowModel> /*置換欄 (FR-403。開いているときだけ Some。04 §8.4)*/,
                        focus: BarFocus /*Search | Replace | Button。ハードウェアカーソルを置く欄 (ボタンのときは先頭セル)*/ }
struct ReplaceRowModel { label: CellText /*ui.search.replace_label*/, input: InputFieldModel, button: CellText /*ui.search.replace_all_button*/ }
// eve-core の型 (境界型ではない。件数の文言を作る元)
enum SearchCount { Idle, Running { found: u32 }, Exact { current: Option<u32>, total: u32 },
                   AtLeast { current: Option<u32>, total: u32 } /*件数上限で打ち切り*/, Approx { total: u32 } /*編集後の「約」(03 §12.2)*/, NoMatch }
struct StatusModel { items: Vec<StatusItem> }
struct StatusItem { kind: StatusKind /*Path | Dirty | ReadOnly | Loading | Saving | ExternalChange (外部変更を無視した文書、03 §9.5) | Degraded (長大行などの縮退) | Chord (保留中のチョード) | Selection | Position | Encoding | Eol。v0.6 の M43 で Mode を足す (§8.2.1)*/,
                    long: CellText, short: Option<CellText> /*core が言語ファイルから解決した短い形*/, priority: u8 /*大きいほど残す*/,
                    align: StatusAlign /*Left | Right: ステータスバーの左詰め群・右詰め群のどちらに置くか (04 §8.7)*/ }
struct HintModel { context: HintContext, items: Vec<HintItem> }
enum HintContext { Normal /*編集面にフォーカスがあり、チョードの保留もない*/, Overlay /*オーバーレイ・検索バーにフォーカスがある、またはチョードの保留中 (04 §8 / 07 §11.6 の overlay)*/,
                   /* Panel: パネルにフォーカスがある。v0.6 の M41 で足す (§8.2.1) */
                   /* Palette | Prompt | Confirm | Search | Chord … は v0.2 以降の予約 (文脈を細かく分ける版で足す) */ }
struct HintItem { keys: Vec<KeyLabel>, text: CellText, short_text: Option<CellText> /*予約。v0.1 のヒント語は短い形を持たない (07 §17)*/, priority: u8 /*07 カタログの「ヒント」列の優先度*/ }
                                            // ステータス項目の優先度と短い形の MessageKey の正本は 04 §8.7
struct KeyLabel { strokes: Vec<KeyStroke> }  // `Ctrl+K H` は 2 ストローク。表記 (`Ctrl+S` / `^S`) は言語に依存しない ASCII 表記で frontend が作る
struct KeyStroke { mods: Modifiers, key: KeyCode }
struct PaneFrame {
    view: ViewId, rect: CellRect /*本文 (ガター + テキスト) の矩形。見出しを含まない。編集面の左上が原点*/, revision: (Revision, ViewRevision),
    gutter_width: u16,
    rows: Vec<RenderRow>,                    // 可視行
    cursors: Vec<CellPos> /*rect の左上が原点。可視範囲のすべてのカーソル (主と主でないもの)。v0.5 の M32 の複数カーソルでも意味と形は変えない:
                               フォーカスのペインでは Frame.primary_cursor に当たるセルが主で、frontend はほかを反転で描く (03 §4.5.5、04 §9)*/, focused: bool,
    active: bool,                            // v0.5 (M30): Window のフォーカスのペイン (オーバーレイ・検索バーの間も真)。focused (入力の行き先) とは別
    bar: Option<PaneBarModel>,               // v0.5 (M30): ペインの見出し。ペインが 2 つ以上で縮退表示でないときだけ Some (03 §9.9 の PANE-10)
    // hit: Option<HitMap>                  // セル → 文書位置 の逆引き情報。未実装 (v0.2 のマウスは frontend の位置変換で足りた。v0.5 の複数ペインでも作らない)。要るようになったら C2 の追加で入れる
}
// ── v0.5 の複数ペインとタブライン (03 §9.9。追加だけで、CONTRACT_VERSION は 0 のまま) ──
struct PaneBarModel { rect: CellRect /*1 行。編集面の座標*/, items: Vec<StatusItem> /*Path・Dirty・ReadOnly。ステータスバーの左群と同じ文言・優先度*/ }
                                            // frontend はステータスバーと同じ規則で省略し、PaneFrame.active の見出しを強調する (ロールは 07 §8.8)。
                                            // core が入れる StatusKind は Path・Dirty・ReadOnly だけ (TabItem も同じ)。ほかの種類を足すときは 03 §9.9 に書き足す。
                                            // frontend は種類で描き分けず、ステータスバーの左群と同じに並べる (知らない種類も同じに扱う)
struct Divider { rect: CellRect /*1 列。編集面の座標。高さは親の分割の全体*/ }   // 区切りを指す識別子は、ドラッグを入れる版で Option のフィールドとして足す
struct TabLineModel { tabs: Vec<TabItem> /*開いた順 (buffer.next と同じ順)*/, active: Option<usize> /*フォーカスのペインの文書の添字*/ }   // FR-510 の PR (M32 の段 1) で足した
struct TabItem { doc: DocumentId, items: Vec<StatusItem> /*見出しと同じ Path (同じ名前の区別を含む、03 §9.9 の PANE-11。cut は Middle)・Dirty・ReadOnly*/ }
struct RenderRow { source: RowSource /*doc line + wrap index (折り返しは v0.2) | virtual*/,
                   gutter: Vec<Span>, spans: Vec<Span>,
                   clipped_left: bool, clipped_right: bool,   // 水平スクロールで左右に続きがある (FR-506)
                   width_risky: bool }                        // 幅危険書記素を含む (TUI は行単位で再出力する、04 §4.7)
// オーバーレイの文言 (title・error・footer・nav_hint・no_match 等) はすべて core が解決済みの CellText で渡す。frontend は MessageKey を解決しない (§8.2 の後の箇条)
enum OverlayModel {
    List    { title: CellText, input: InputFieldModel, items: Vec<ListItem>, first: usize /*表示窓の先頭の項目番号*/, selected,
              footer: CellText /*件数・操作の案内 (件数は core が文言にする)*/, no_match: CellText /*0 件のときの文言 (パレットは ui.palette.no_match)*/ },
    Prompt  { title: CellText, input: InputFieldModel, hint: Option<CellText>, error: Option<CellText> /*入力の検証エラー (例: 行番号の欄に数値でない文字列。範囲外の行番号はエラーにせず最終行に丸める、FR-306)*/ },
    Confirm { title: CellText, message: CellText, details: Option<Vec<CellText>> /*対象の一覧などの補足行 (解決済み)*/, choices: Vec<Choice>, default: ChoiceId, focused: ChoiceId /*Tab・矢印で移動。初期値は default*/,
              nav_hint: Option<CellText> /*ui.confirm.nav_hint (04 §8)*/,
              details_first: usize /*v0.6 の M42 で足す: 描き始める details の添字。既定 0 (§8.2.1 の CFD-6)*/,
              reason_untrusted: bool /*v1.L: 要求理由が非信頼であることの表示指示 (03 §14.6)。コードにはまだ無い*/ },   // 破壊的操作・AI 承認の既定は「拒否」側
    Help    { title: CellText, lines: Vec<HelpLine { kind: HelpLineKind /*Heading | Subheading | Body | Entry*/, key: Option<CellText>, text: CellText }>, scroll: usize, footer: CellText },               // v0.2 (ヘルプ画面、FR-514)。v0.2 はタブなしの 1 本のスクロールで、help.keys / help.commands は該当の節へスクロールして開く。v0.1 は変種の予約のみ
    Diff    { .. },                                                         // v1.L (AI 差分承認・ディスク比較)
}
struct Choice { id: ChoiceId, label: CellText, key: Option<char> /*アクセラレータ (§7.2 K1)*/, destructive: bool /*既定ボタンにしない*/ }
struct ListItem { label: CellText, detail: Option<CellText>, match_ranges: Vec<Range<usize>> /*label の書記素番号の半開区間。バイト位置ではない、03 §14.6*/, keys: Vec<KeyLabel>, disabled_reason: Option<CellText> /*解決済みの文言 (幅は core が計算済み)*/ }
struct Span { text: String, width: u16, style: Style }  // style は解決済み。v0.1 の案の SpanText (短い文字列はインライン) は作らず String にした。v0.6 の M37 で String のまま確定した (STR-C7、10 の OQ-222)。行のバッファと範囲の列の形は、C3 の前に見直す
struct Style { fg: Color, bg: Color, mods: StyleMods /*bold / italic / underline / reverse / dim のビット。キー修飾の Modifiers とは別の型。下線の種類は無い (LSP の診断の版で決める、STR-C7)*/, underline_color: Option<Color> }
enum Color { Default, Rgb(u8,u8,u8), Indexed(u8) }
```

- **スタイルは core で解決済み** (テーマ・シンタックス・選択・検索一致・診断の Decoration を優先度順に合成した結果)。
- **色の段 (ADR-0027)**: テーマ解決 (eve-config) は各ロールについて truecolor / 256 / 16 / mono の **4 段の Style を事前に計算** して `ResolvedConfig` に持つ (v0.1 の組込みテーマが明示するのは truecolor と mono の 2 段で、256 / 16 は truecolor の値からの近似で埋める。ユーザーテーマ (v0.2) も省略した段は近似。近似規則は 04 §12.3 / 07 §8)。core は Frame 生成時に `Capabilities.color_depth` の段を選び、その段の色 (`Rgb` / `Indexed` / `Default`) と属性で Style を作る。セルごとの変換はしない。frontend は再縮退しない (eve-tui は最終防衛として、段を超える色が来たときだけ近似する)。
- **端末既定色**: 既定テーマ (OQ-27 で確定) は本文に `Color::Default` を使う。TUI はそのまま端末の既定前景/背景で描く。
- **不変条件 INV-F1**: Frame に入る **すべての外部由来文字列** (ファイル内容、ファイル名・パス、外部プロセス・LSP・AI 由来のメッセージ、タイトル) は無害化済みであり、**制御文字と不正バイトのエスケープ文字 (PUA `U+10FF00..`) を含まない** (可視記号に展開済み、NFR-503)。frontend は Span をそのまま出力してよい (eve-tui は最終防衛線として再検査する、04 §4.9)。
- **幅の計算は core だけが行う**: 編集面に加えて、クローム (ステータスバー・ヒントバー・メッセージ行・検索バー) とオーバーレイのすべての文字列の幅を、core が eve-text の幅関数と `view.ambiguous_width` の設定で計算して `Span.width` / `CellText.width` に入れる。frontend (eve-tui) は幅関数を持たず (eve-tui は eve-text に依存しない。自分で足す装飾記号の幅だけを定数表で持つ)、幅の足し算、優先度による項目の省略、`CellText.cut` に従う Span 単位の切り詰め、入力欄の横スクロールだけを行う。これで曖昧幅の設定がクロームと入力欄のカーソル位置 (IME の候補窓) にも同じく効く (NFR-605 / FR-605)。
- **Span の契約 (編集面)**: `RenderRow.spans` の各 `Span` は **1 書記素**、または **含まれる全書記素の幅が同じ** (例: ASCII の連続で全書記素の幅が 1) のどちらかにする。frontend は幅関数を持たないので、Span の中のセル位置は `width` を書記素数で割って求め、継続セル (全角の右半分) の置き方もこれで決める。幅の異なる書記素を 1 つの Span に混ぜない (タブの展開結果は空白の Span)。クロームとオーバーレイの Span は `CellText.cut` の規則 (上記) に従う。
- **幅危険書記素の分類は eve-text (03 §13) が所有** する (幅関数と同じ場所)。04 は端末実測に基づく補正値と、`width_risky` 行の再出力戦略を持つ。
- **可視範囲のみ生成**: Frame 生成コストは「可視行数 × 可視列数」に比例し、文書サイズに依存しない (§14)。
- **差分**: TUI では ratatui のセル差分が最終的な出力量を最小化する。`dirty` は将来用の予約。
- **シリアライズ**: `eve-view` の型は serde (optional feature `serde`) 対応とし、feature は v0.1 で定義する (§4.3 R4、OQ-120)。用途は版ごとに増える: v0.1 はテスト (型のシリアライズの単体テスト) だけ、駆動 API は v0.2 以降 (dev)、契約テスト (Frame JSON ゴールデン) は後の版 (§8.4)。v0.1 のスナップショットは serde を使わない ASCII の Frame (09 §3)。**配布ビルドでは serde を有効にしない** (サイズ。駆動 API の同梱は OQ-120)。
- **UI 文言は core が解決してから Frame に入れる** (NFR-603): Frame・`MessageModel`・`StatusModel` 等の文言は、core が `MessageKey` と引数を選択中の言語で文字列に解決したもの (`{key:<command_id>}` の表記の解決を含む) で、frontend は言語ファイルを持たず `MessageKey` を解決しない。狭い画面で使う **短い形** (例 `[読込中 45%]` → `45%`、`行 6, 桁 22` → `6:22`) も言語に依存するので、core が言語ファイルから解決して `short` / `short_text` に入れる (FR-503 AC-2)。frontend は優先度 (`priority`) の低い項目から落とすか短い形に替えるだけで、文言を作らない。オーバーレイの見出し・エラー・案内 (`title` / `error` / `footer` / `nav_hint` / `no_match`)、検索の件数 (`count_text`)、小さすぎる端末の文言 (`ChromeTexts.too_small`) も同じく core が解決して入れる。frontend が自分で作ってよい文字は、言語に依存しない ASCII のキー表記 (`KeyLabel`) と装飾記号 (`…` `‹` `›` 等) だけ。言語ファイルの書式・言語の選択順は 07 §17、置き場所は §12.2。
- **意味的 UI モデルの詳細** (各 OverlayModel の状態遷移・操作) は 03 に節を設ける (02 は骨格)。

#### 8.2.1 v0.6 で足す型 (M37 の eve-view の設計)

v0.6 で `eve-view` に足すものを、ここで 1 本に並べて決める (08 §2.7 の M37。v0.6-plan §1.4 の R-5)。**型を足すのは使う版の実装の PR** (下の「実装の順」) で、それまではコードに置かない (`eve_view::unstable` も作らない)。v0.5 までの型から見ると、どれも §8.4 の C2 の「追加だけ」で、`CONTRACT_VERSION` は 0 のまま。**ここで足す型そのものは、v0.6.0 の RC の凍結までは C1 と同じ扱い** (消費者 (TUI と eve-testkit) を同じ PR で直せば、形を変えてよい。先に本節を直す) で、凍結から C2 の対象にする (§8.4)。ここに無い型が要ると分かったときも、その PR で先に本節を直す。

今の `Query::Windows` の focus が検索バーを返さず (ペインを返す) `Frame.focus` と食い違う不具合は、型の追加ではないので本節の対象にせず、M41 の前に別の `fix` の PR で直す。

```rust
// ── パネル (M41 の「パネルの土台」の PR)。frame.rs。Frame には panels: Vec<PanelModel> を足す (§8.2) ──
#[derive(Clone, Debug, PartialEq, Eq)]
struct PanelModel {
    id: PanelId,
    side: PanelSide,
    extent: u16,               // 編集面から取るセル数。Left は列数で、編集面との境の 1 列を含む
    title: CellText,           // 見出し (パネルの最上行。cut は End か Middle)
    active: bool,              // Window のフォーカスがこのパネル。オーバーレイを開いている間も真のまま (PaneFrame.active と同じ考え。入力の行き先は Frame.focus)
    body: PanelBody,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive] enum PanelId { Files }           // パネルの種類 = 1 つの実体。同じ種類を複数出す版では、番号を持つ変種を足す。Copy を保つ。
                                                   // Files はキーマップの panel.files (07 §7.1) と when の panel.focus == "files" (07 §7.3) に当たる
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive] enum PanelSide { Left }          // Right / Bottom は最初の利用者の版で足す (Bottom の extent は行数)
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive] enum PanelBody { Tree(TreeModel) }   // List / Log / Chat は最初の利用者の版で変種を足す。どれも中身は 1 つの struct にする
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct TreeModel {
    rows: Vec<TreeRow>,        // 見える窓だけ
    first: usize,              // rows[0] の通し番号
    selected: Option<usize>,   // 選択の行の通し番号。窓の外のこともある
    total: usize,              // 開いている行の総数
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct TreeRow {
    id: PanelRowId, depth: u16 /*最上位が 0*/,
    kind: TreeRowKind,         // 種類の印にだけ使う
    expanded: Option<bool>,    // Some なら開閉できる行 (開いていれば true)。開閉の印はこれだけで決める。v0.6 の core は Dir だけに入れる
    label: CellText,           // 名前だけ (パスではない)。cut = Middle、INV-F1
    excluded: bool,            // 除外に当たるが、表示を求められたので出している行
    width_risky: bool,         // label に幅危険書記素を含む (分類は core。RenderRow.width_risky と同じ、04 §4.7 (b))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive] enum TreeRowKind { Dir, File, Symlink, Notice /*「調べています」「読めません」「ほか N 件」など、開けない行*/ }
id_type!(PanelRowId);          // ids.rs。ほかの ID と同じ形 (pub u64。eve-core が採番する)。寿命は PNL-7

impl Frame {                   // パネルの取り分の計算は、この 3 つだけに置く (PNL-1)
    fn size_with_panels(&self) -> CellSize;      // パネルを引く前の大きさ = size に各 extent を足したもの
    fn surface_origin(&self) -> CellPos;         // 「パネルを引く前の矩形」の左上から見た、編集面の左上
    fn panel_rects(&self) -> Vec<CellRect>;      // panels と同じ順の矩形 (境を含む)。原点は「パネルを引く前の矩形」の左上
}

// 既存の #[non_exhaustive] の enum へ足す変種 (M41。FocusTarget と ChromeTarget は Copy のまま)
FocusTarget::Panel(PanelId)
HintContext::Panel
ChromeTarget::PanelRow { panel: PanelId, row: PanelRowId }   // パネルの行の上
ChromeTarget::Panel { panel: PanelId }                       // 見出し・行の無い所 (境の上は含まない)

// ── 外部コマンドの確認 (M42) ──
OverlayModel::Confirm { details_first: usize /*既定 0: 描き始める details の添字*/, .. }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ConfirmRoom { details: CellSize /*詳細の欄の下限の幅と行数*/, choices_fit: bool /*選択肢が 1 行に全部入ると約束できる*/ }
fn confirm_room(surface: CellSize, choices: &[Choice]) -> ConfirmRoom;   // 純関数 (CFD-1)

// ── モードの表示 (M43) ──
StatusKind::Mode
```

**パネル** (言葉: `W` = `Resize` の列数 (パネルを引く前)、`T` = ペインの木の最小の列数 (03 §9.9 の PANE-4。葉が 1 つなら 20)。利用者に見える名前は「ファイルツリー」にそろえる)

| ID | 規則 |
|---|---|
| PNL-1 | **配置は core が列を引く**: frontend が送る `Resize` の列数はパネルを含み、core がパネルの `extent` を引いた残りを編集面 (`Frame.size`) にする (タブライン・検索バーの行と同じ形、03 §9.9 の PANE-12 (b))。出し入れ・幅の変化・フォーカスの移動で `Resize` を送り直さない。frontend は `extent` を変えない。`panels` の並びは **外側から置く順** で、残りの矩形の `side` の端から `extent` を順に取り、全部を取った残りが編集面になる。この計算は `Frame::panel_rects` / `surface_origin` / `size_with_panels` だけに書き、eve-tui と eve-testkit はこれを使う (自分で足し引きしない) |
| PNL-2 | **幅** (core の純関数。状態を持たない。引き算は飽和、掛け算は `u32`): 中身の幅 = `min(30, W × 40 / 100, W − 1 − T)` (割り算は切り捨て)。これが 15 以上なら `extent` = 中身 + 1 (境)、15 未満なら **隠す** (`panels` に入れない)。縮めてから隠し、ペインの縮退表示 (PANE-4 (b)) より先に隠す。したがってパネルを出している間の編集面は 20 列以上で、葉が 1 つのとき出せるのは `W ≥ 38` (40% の条件) から。値 (30・15・40%) は 04 §3.4 のもので定数 (中身の幅。境を含まない)。幅の設定とドラッグは v0.6 では持たない |
| PNL-3 | **隠れたとき**: 開いているという状態は core が保ち、`W` か木が変わって入るようになれば自動で出す。隠れるときにフォーカスがパネルにあれば編集面へ移し、また出てもフォーカスは編集面のまま。隠れたときに 1 回メッセージで知らせ、隠れている間はステータスバーに `StatusKind::Degraded` の項目 (優先度 2。狭い画面で先に落ちてよい) を出し続ける。隠れている間の **開閉の操作** (`workspace.toggle_tree`) は「閉じる」で、閉じたと知らせる。**フォーカスの操作** (`workspace.focus_tree`) は、フォーカスを移さず「入らない」と知らせる。閉じているときに開く操作をして入らなければ、開かずに知らせる (後で急に出ない)。セッションの復元 (FR-121) は開いた状態を持ち、入らなければ隠れた状態から始めて、入るようになれば出す。1 回の変化で縮退表示にも入ったときは、パネルの知らせを先に積み、`info.pane.collapsed` をメッセージ行に残す (ペインが隠れる方が影響が大きい。パネルは `Degraded` の項目で分かる)。文言のキーは M41 で足す。行数ではパネルを隠さない (検索バーの出し入れで列が変わり、折り返しが動くのを避ける)。画面が `Capabilities.min_surface` を割るときの表示は今と同じ |
| PNL-4 | **分割との関係**: 分割の可否 (PANE-4 (a)) は、列は `W`、行は `size.rows` で判定する (編集が先)。分割した後に PNL-2 で計算し直すので、パネルは縮むか隠れる。ペインの縮退表示の判定は、パネルを引いた後の編集面で行う (PNL-2 により、パネルが出ている間は列の不足で縮退しない) |
| PNL-5 | **高さと見出し**: パネルは編集面と同じ行 (タブラインの下、検索バー・クロームの上) で、高さは `Frame.size.rows`。タブライン・検索バー・クロームは全幅のまま。最上行が見出しで、残りが `rows` の窓 (`rows.len() ≤ size.rows − 1`)。窓が 0 行のときは、行のキー (上下・`Enter` など) とホイールは何もしない。オーバーレイと which-key は、今と同じく画面の全体に対して置き、パネルの上に重ねてよい |
| PNL-6 | **スクロールと選択**: core は選択を **`PanelRowId` で** 持ち、`selected` (通し番号) は Frame を作るときに求める。キーで選択を動かしたら、選択が窓に入るように `first` を最小限動かす。ホイールは `first` だけを動かし、選択は変えない (選択が窓の外に出てよい)。端を越えない。**選択が窓の外のときの `Enter`** は、1 回目は窓に戻すだけで、開閉も「開く」もしない。**選択の項目が消えたとき** は `selected` を `None` にし、黙って隣の行へ移さない。次の `Enter` と上下のキーは、消えた位置に近い行を選び直すだけ。0 件・読込中・読めないは `Notice` の行で表し、空を表すフィールドは作らない。窓の行数か総数が変わったら `first` を範囲に丸める |
| PNL-7 | **行は ID で指す**: マウスの入力は行番号ではなく `PanelRowId` で行を指す。Frame を作った後に一覧のジョブの結果で行がずれても、押した行と違うファイルを開かない。core は、今の一覧に無い ID と、出していないパネルへの入力を捨てる。**ID の寿命**: 全パネルを通して一意で、使い回さない。親のディレクトリが開いている間は、読み直しても同じ項目 (同じ親の同じ名前) は同じ ID。親を閉じて開き直したら別の ID でよい。`Notice` の行は、種類と親が同じなら同じ ID |
| PNL-8 | **フォーカス**: `Frame.focus` は、オーバーレイ > 検索バー > パネル > ペインの順に決める。パネルのフォーカスは Window に 1 つの状態として core が持ち (フォーカスのペインはその下に残る)、オーバーレイを閉じるとパネルへ戻る。検索バーを開く・ペインへ移る操作・本文やペインの見出しやタブのクリックは、パネルのフォーカスを外す (パネルから文書を開いたときにどちらに残すかは M41)。**検索バーを開いたままパネルへフォーカスを移すとき** (パレット経由など) は、PANE-6 (a) と同じく検索バーと進行中の検索を閉じ、Undo の結合を封印する。`focus` がパネルの間、`PaneFrame.focused` は全部偽。`PaneFrame.active` は意味を変えず、フォーカスのペイン (= ファイルを開く先) で真のまま。パネル・検索バー・オーバーレイの間に「フォーカスのペイン」を知る手段は `PaneFrame.active` で、`WindowInfo` に足すのは要る版で決める。focus を決める関数は 1 つにし、`Frame` と `Query::Windows` の両方が使う |
| PNL-9 | **文字の行き先**: パネルにフォーカスがある間、`Text` (IME の確定を含む)・`Paste`・`ClipboardContent` を本文に入れない。キーマップ (`panel.files` の層。07 §7.1、M41) が照合するのは **単一書記素の `Text` だけ** で、複数書記素の `Text`・`Paste`・`ClipboardContent` は先頭も照合せずに全部捨てる (確認ダイアログと同じ)。捨てたら、パネルにフォーカスがある間に 1 回だけ知らせる (フォーカスを移し直したらまた 1 回。文言は M41。`ClipboardContent` は、貼り付けを捨てたと分かる文にする)。オーバーレイの入力欄が開いていれば、今と同じくそちらへ入る。本文を編集するキーの割当を、パネルにフォーカスがあるときに本文へ通さない。M38 の文字の行き先の関数に「パネル」の行き先を足す |
| PNL-10 | **`Esc`**: 04 §7.5 の順で、「警告・エラーのメッセージを消す」の次、「読込の中止」の前に「パネルにフォーカスがある → 編集面へ戻る (パネルは閉じない)」を置く |
| PNL-11 | **カーソルと座標**: `primary_cursor` は編集面にフォーカスがあるときだけ `Some` で、パネルのときは `None`。ハードウェアカーソルは frontend が、選択の行が窓にあればその名前の先頭のセル、無ければ見出しの先頭に置く (形は Bar。読み上げと IME の候補窓のため)。`PaneFrame.rect`・`PaneBarModel.rect`・`Divider.rect`・`primary_cursor` の原点は、今までどおり編集面の左上 (パネルが出ても値の意味は変わらない)。frontend が `surface_origin()` を足して出力し、マウスでは引く (タブラインの行 = eve-tui の `surface_top` は、これとは別に足す) |
| PNL-12 | **マウス** (TUI の判定の順は 04 §6.8): パネルの上の左 `Down` とホイールの上下だけを `ChromeMouse` で渡す (行の上は `PanelRow`、見出しと行の無い所は `Panel`。`row` / `col` はパネルの矩形の左上が原点)。`Drag`・`Up`・中と右のボタン・横のホイールは渡さない。**境の上の操作は何も渡さない** (境のドラッグを入れる版で変種を足す)。本文で押したドラッグは、パネルの上に出ても押したペインのまま渡す。何をするか (フォーカス・選択・開閉・開く) は core が決める (M41)。オーバーレイか検索バーが開いている間は捨てる (PANE-6 (c)) |
| PNL-13 | **行の字下げ** (TUI と ASCII の Frame で同じ式): 中身の幅 `N = extent − 1`、固定の欄は 4 セル (選択の印・除外の印・開閉と種類の印・空白)。字下げ = `min(2 × depth, N − 4 − 8)` (飽和)、名前の幅 = `N − 4 − 字下げ` (`N ≥ 15` なので 8 セル以上)。並びは [選択の印][除外の印][字下げ][開閉と種類の印][空白][名前]。開閉と種類の印は、`expanded` が `Some` なら開閉の印、`None` なら `Symlink` の印か空白 |

**パネルの不変条件** (試験で確かめる。ヘッドレスでも TUI でも同じ)

- `size_with_panels().cols = W` (`panels` が空でも成り立つ)。`panels` が空でなければ `size.cols ≥ T`。`panel_rects()` は互いに重ならず、編集面の矩形と合わせて「パネルを引く前の矩形」をちょうど覆う。
- `focus == Panel(id)` なら `panels` に `id` があり、その `active` が真。`active` が真のパネルは高々 1 つ。同じ `PanelId` は 1 つまで。**`search` が `Some` なら `active` が真のパネルは無い**。
- `rows` の ID は重複しない。`first + rows.len() ≤ total`、`selected < total`。`title` と `label` は INV-F1 を満たす。
- `panels` が空の Frame は v0.5 と同じ意味で、ASCII の Frame も TUI の出力も 1 バイトも変わらない。

**ヘッドレスの ASCII の Frame** (eve-testkit。`panels` が空でないときだけ)

- ペインが 1 つでも格子の形で出し、`panel_rects()` の場所にパネルを置く (最後の 1 列は境の `|`)。タブラインは最上行に `size_with_panels().cols` の幅で並べる。末尾の `cursor:` / `secondary:` の行は、編集面の座標のまま (パネルの列を足さない)。
- 見出しはペインの見出しと同じ並びで、`active` なら `> 名前 ===`、ほかは ` 名前 ---`。ペインが 2 つ以上でパネルが `active` の間、フォーカスのペインの見出しは `> a.rs -----` (印だけ残して帯にしない。04 §3.4 (h))。
- 行は PNL-13 の並びで、選択の印 `*`、除外の印 `-`、開閉と種類の印 `v` (開いている) / `>` (閉じている) / `@` (`Symlink`) / 空白。余りは空白で埋め、名前は `CellText.cut` で縮める。

**実装で落としやすい所** (コードは v0.5.1 の時点で確かめた。M41 の「パネルの土台」の PR で全部を直す)

| 所 | 直すこと |
|---|---|
| eve-tui の `frontend.rs` の `Frame.size` との比較と、`chrome/layout.rs` の `frame_size()`・`for_frame` | 列は `size_with_panels()` で比べる (忘れると、`Resize` を送り続ける) |
| eve-tui の `mouse.rs` のタブの並べ方と、eve-testkit の `ascii.rs` の `tab_line_text` | 幅は `frame.size.cols` でなく `size_with_panels().cols` |
| eve-tui の `buffer.rs` (ペイン・見出し・区切り・主と副のカーソル・`risky_rows`) とマウスの幾何の写し | 行に `surface_top` を足している所すべてで、`surface_origin()` も足す (マウスでは引く)。`TreeRow.width_risky` の行も、その画面の行を `risky_rows` に入れる (分類は計算し直さない) |
| 試験の補助 (eve-tui の `tests/` の `buffer.rs`・`chrome.rs`・`sanitize_output.rs`・`snapshots.rs`・`vscreen.rs`) | `f.size.cols` を端末の幅に使っている。`size_with_panels()` に替える |
| eve-core の `apply_viewport` | 列の引き算 (PNL-2)。木を替える操作でも計算し直す (下の行) |
| eve-core の `split_pane` (`editor/pane_cmds.rs`) | 判定に `surface_size()` をそのまま使っている。列は `W`、行は `size.rows` で見る。木を替えたら、**`focus_pane` と `after_relayout` の前に** PNL-2 を計算し直す (そうしないと、縮退表示になったと誤って判定し、`info.pane.collapsed` が出る)。ペインを閉じる操作も同じ |
| eve-core の `focus_pane`・`click_tab`・`cycle_focus` | 既にフォーカスのペイン・アクティブなタブ・ペインが 1 つのときは、早く戻るか断る。その前にパネルのフォーカスを外す |
| eve-core の `on_chrome_mouse` (`view/mouse.rs`) | 左の押下以外を先に捨てているので、パネルのホイールが届かない。対象を見てから捨てる |
| eve-core の入力の入口 (`editor/mod.rs`) と `contexts_for`、`focus` を並べた試験と fuzz の表 | パネルの行き先を足す |
| eve-view の `PaneFrame.active` / `focused` と `Frame.focus`・`primary_cursor` の rustdoc | 「オーバーレイ・検索バーを開いている間」にパネルを足す。`active` の見出しの強調は、パネルが `active` の間は印だけ |

**モードの表示とカーソル** (M43)

- **`StatusKind::Mode`** を足す。`StatusItem` の `long` / `short` に core が解決した文言を入れ、左群の **先頭**、優先度 5 (04 §8.7)。`PaneBarModel` と `TabItem` には入れない (モードは Window の入力の状態で、ペインや文書のものではない)。`keys.preset` が既定のときは項目を出さないので、既存のゴールデンは変わらない。打ちかけの数とオペレータは、既存の `StatusKind::Chord` の項目で出す (新しい種類を足さない)。
- **`HintContext` は足さない**: モードで替わるのは項目の中身で、core が `Normal` の項目を替える。`:` の欄は `OverlayModel::Prompt` で足りる。
- **ブロックカーソルは今の型で足りる**: `CursorPlacement.shape` に `Block` と `Underline` があり、eve-tui は DECSCUSR に変換し、終了時に戻している。今は core が常に `Bar` を入れているだけなので、M43 で core が形を選ぶ。`shape` が `Block` のとき、`primary_cursor` は見せる文字の先頭のセルを指す。ビジュアルのように選択の `head` と見せる位置が 1 つずれる場合は、core が `PaneFrame.cursors` の主のセルと `primary_cursor` を **同じだけ** ずらす (frontend は 2 つが一致するセルを主とみなす)。副カーソルは形を持たず、反転 + 下線のまま (04 §9)。形を変えられない端末でも、モードは `StatusKind::Mode` の文字で分かる。

**外部コマンドの確認** (M42)

- **3 つ目の選択肢は、今の型で足りる**: `Confirm.choices` は任意の数で、3 つ以上の選択肢の確認が既にある (保存の競合など)。
- **複数行のコマンドは、行としては並べられるが、全文を見せられない**: `details` は 1 行 = 1 つの `CellText` で渡せるが、TUI は幅を超えた行を `…` で切り、行数が足りないときは描ける最後の行を縮めて `…` を付け、残りを描かない。スクロールは無い (04 §8.3)。実行する引数の後ろの方が画面の外に隠れるので、承認の材料として足りない。そこで、**core が、frontend が必ず描ける下限の幅で行を分けておき** (切れない)、`details_first` で送る。描き方の規則は増やさない。

| ID | 規則 |
|---|---|
| CFD-1 | **下限の大きさは eve-view の純関数 1 つで決める**: `confirm_room(surface, choices)`。`surface` は `Resize` の大きさ (オーバーレイを置く場所。検索バー・タブライン・パネルを引かない)。`details` = `(cols − 8, rows − 6)` (飽和。今の eve-tui の式から: 枠は画面の幅 − 4 までで、枠と余白が 4。枠 2・本文 1・空行 1・ボタン 1・案内 1)。`choices_fit` = `Σ(label.width + 1) + 3 × (選択肢の数 − 1) ≤ cols − 8` (1 は選択の印、3 は間)。**約束**: frontend は、確認の詳細に `details` 以上の行と、(行の幅と `details.cols` の小さい方) 以上の幅を使い、`choices_fit` なら選択肢を全部描く。eve-tui の試験で、すべての大きさ (1×1〜200×60) についてこの約束を縛る (`chrome/confirm.rs`・`box_width`・`button_spans` を変えて破れば落ちる)。この式を変えるときは両方を同じ PR で直す |
| CFD-2 | **行を分けるのは core**: 外部コマンドの確認では、core が元の項目 (見出しと中身) を持ち、`details.cols` の幅で行を作る (書記素の間でだけ分ける。全角をまたがせない)。`Resize` か幅の設定の変化で、`details.cols` か文字の幅が変わったら作り直す。ほかの確認の `details` は今のまま (分けず、送りもしない) |
| CFD-3 | **core が作る行** (少なくとも次を、それぞれ独立した項目で出す。空白でつないだ 1 行にしない): 警告 (文字で、先頭に置く)、起動する実行ファイルの絶対パス、その実体 (リンク・別名の先。違うとき)、引数 (1 つずつ)、作業フォルダ、渡す範囲の大きさ、「このツールはプロジェクト内のコードを実行する可能性があります」(`spikes/S-28/REPORT.md` の「確認ダイアログに出すもの」)。**各行の先頭に core の見出しを付ける**: 項目の最初の行は「引数 3/12」のように種類と番号、続きの行は「続き」。**引数は始まりと終わりに印を付ける** (最初の行の見出しの後と、最後の行の末尾)。したがって引数の中身で偽の項目・警告・続きを作れない。**見えない文字**: `cell_text` は制御文字・双方向制御・不正バイトを可視の記号にする (INV-F1) が、**タブは空白 1 つ、全角空白などの空白は空白のまま** になる。そこで引数とパスは、`cell_text` に渡す前に、タブ・前後の空白・連続する空白・半角でない空白を見える形に置き換え、空の引数も印の組で見えるようにする。行の総数の上限は M42 で決め、超えたら確認を出さずに断る (省いて見せない) |
| CFD-4 | **選択肢**: 既定とフォーカスの初期値は「キャンセル」。実行する選択肢 (今回だけ・覚える) はどちらも `destructive = true`。`reason_untrusted` は使わない (v1.L のまま) |
| CFD-5 | **実行する選択肢を受ける条件** (全部を満たすまで、`Enter` もアクセラレータも受けず、足りない理由 (広げる・最後まで送る) を知らせる。キャンセルはいつでも受ける): (1) `choices_fit` が真 (選択肢が隠れたまま、アクセラレータだけで実行できないように)。(2) `details.rows ≥ 3` (送って読める最小。CFD-6)。(3) **すべての行を見せ終えた** (CFD-6。詳細が `details.rows` に入りきるなら、開いた時に満たす)。**見込みの値**: 選択肢が「今回だけ実行」(12 セル)・「覚えて実行」(10)・「[Esc] キャンセル」(16) なら 38 + 3 + 6 = 47 セルで、画面の幅 55 列以上が要る。行は `surface.rows ≥ 9` = 端末 12 行以上 (クローム 3 行)。したがって **40 列の端末では実行できない** (40×12 では詳細が 32 列 × 3 行で、読んでキャンセルはできる)。80×24 は 72 列 × 15 行。1 文字キーの表記 (`[X] `) を付けると 1 つにつき 4 セル増える。文言の長さは M42 でこの値を見て決める |
| CFD-6 | **送り** (`details_first` = `f`、行の総数 `n`、下限の行数 `r = details.rows`)。**描き方**: `f = 0` は今の見た目のまま (入りきらなければ、描ける最後の行を縮めて `…` を付ける)。`f > 0` は、詳細の欄の 1 行目を `…` だけの行にし、2 行目から `details[f]` 以降を描く。下に続きがあれば、最後の行は `f = 0` と同じに縮めて `…` を付ける。**見えたと数える行** (下限の行数で数える): `…` を付けた行と `…` だけの行は数えない。`n ≤ r` なら全部。`f = 0` で入りきらなければ `0..r−1`。`f > 0` なら `f..f+r−2`、末尾まで入る (`f + r − 1 ≥ n`) なら `f..n`。**1 回の量** = `max(1, r − 2)` 行、`f` の上限 = `n − (r − 1)` (`n ≤ r` か `r < 2` なら 0)。**不変条件**: `r ≥ 3` なら、0 から末尾まで送ると、どの行も 1 度は全部が見える。実際の行数が下限より多い frontend でも成り立つ。core は「先頭から途切れずに見せ終えた行数」を持ち、`n` に達したら CFD-5 の (3) を満たす。**キー**: PageUp / PageDown (割当は M42 で 07 §11.6 に足す。矢印と `Tab` は選択肢の移動のまま)。**行を作り直したとき** (`Resize`): 見せ終えていれば、そのままにし、`f` は同じ項目の最初の行に合わせる (中身は同じ)。見せ終えていなければ、`f` と数えた行を 0 に戻す。**確認が置き換わったとき・中身が変わったとき** (CFD-7 のやり直しを含む) は、どちらでも 0 に戻す |
| CFD-7 | **起動の直前の照合**: 確認の答えを受けたら、起動の直前に実行ファイルを解決し直し (ジョブ)、確認に出したもの (絶対パス・実体・識別・大きさ・更新時刻) と違えば **起動せず**、変わった点を詳細の先頭に出して確認をやり直す。**「覚える」も同じ照合に掛ける**: 記録は確認に出したものと結び付け、次に使うときに違えば覚えていない扱いにして確認を出す (記録の形式は M42。`spikes/S-28/REPORT.md` の `ResolvedExe` と「差し替えに気付いたとき」) |
| CFD-8 | **待ち (04 §8.3.1) との関係**: 実行ファイルの解決は I/O でジョブになるので、この確認はいつもジョブの結果で開き、CFW-1 で待ちが自動で当たる。型は要らない。既定がキャンセル (CFW-4 の安全側) なので、打っている途中の `Enter` は実行にならず、キャンセルになる。PageUp / PageDown は CFW-5 と同じくいつでも受け、打鍵には数えるが、CFW-4 (b) の「選択肢を移していた」には数えない。v1.L の権限の確認の「表示直後 300 ms の入力は無視する」(04 §8.3 の (b)) は別の規則で、ここでは緩めない |

**C2 の確認と、直す所** (v0.5.1 のコードで確かめた)

| 追加 | C2 の形 | 直す所 |
|---|---|---|
| `Frame.panels` | `Vec` のフィールド (空が既定)。`Frame` に `#[non_exhaustive]` は付いていない (§8.4。C3 で付ける) | `Frame` を組む 2 か所 (eve-core の `layout/frame.rs` と eve-testkit の `ascii.rs`) に `panels: Vec::new()` |
| `PanelModel`・`PanelBody`・`TreeModel`・`TreeRow` などの新しい型と、`Frame` の関数 3 つ・`confirm_room` | 追加だけ。enum は `#[non_exhaustive]`、struct は付けない | なし |
| `FocusTarget::Panel`・`HintContext::Panel`・`ChromeTarget::PanelRow` / `Panel`・`StatusKind::Mode` | `#[non_exhaustive]` の enum への変種 | eve-view の外の `match` は既定の腕を持つ。eve-view の中の `match` だけ見直す |
| `Confirm.details_first` | 既定が 0 のフィールド (変種の中)。変種そのものには `#[non_exhaustive]` が無い | `Confirm` を組む所 (製品のコードは eve-core の `ui_model/chrome.rs` の 1 か所)、試験の中の組み立て、`..` の無い分解 |
| `Query::Windows` の focus | **型の追加ではない** (答えの値の修正) | 別の `fix` の PR (M41 の前)。この表の PR では変えない |

実装の PR は、`CHANGELOG.md` に `eve-view:` の行と、外部の消費者の移行手順 (`Frame` を組む所に `panels: Vec::new()`、`Confirm` を組む所に `details_first: 0`、分解する所に `..`) を書き、`contract-change` のラベルを付ける。`cargo semver-checks` のゲートで何と比べるかは `chore/ci-public-api` の PR が決めるので、それに従う。

**実装の順**: `Span.text` は替えない (10 の OQ-222) → `Query::Windows` の focus の修正 (別の `fix`) → パネル (M41。`panels` と関連の型・変種・関数を「パネルの土台」の PR で全部足し、TUI とヘッドレスの描画を同じ PR に含める。**最小のファイルツリーのパネル (`Notice` の 1 行でよい) と開閉・フォーカスの経路もこの PR に含め**、下の受入を `Editor` を通して試せるようにする) → 外部コマンドの確認 (M42) → モードの表示 (M43)。構文のロールは eve-view を変えない (色は core が `Span.style` に解決する)。

**後の仕様の PR に残すもの**

| PR | 決めること |
|---|---|
| M41 | 長い名前の全体を見せる場所。`▶` の使い分け (パネルの見出し・選択の行・ペインの見出し・タブ) と、ASCII の縮退で選択の印と閉じた印がどちらも `>` になる重なり。パネルが隠れてフォーカスが移った直後の打鍵が本文に入ることの扱い。パネルから文書を開いた後のフォーカス。見出しに外部由来の名前 (ルートの名前) を入れるか (入れるなら幅危険書記素の扱いも)。文言のキー |
| M42 | PageUp / PageDown の代わりのキーと `nav_hint` の文。**実行する選択肢に 1 文字キーを付けない案 (推奨)**。見た目の似た文字 (ホモグリフ) の警告。右から左の文字を含む引数の見え方の既知の制約。印・見出しの文字と、可視の記号と同じ文字列 (`<U+…>` など) が中身にあるときの区別。行の総数の上限 |
| M43 | パネルにフォーカスがある間のモードの表示と、編集面に戻ったときのモード。文言のキー |

**受入の観点** (実装の PR が試験で確かめる)

| 対象 | 観点 |
|---|---|
| 変わらないこと | `panels` が空・`details_first = 0`・`keys.preset` が既定のとき、既存の ASCII の Frame と L4 のゴールデンが 1 つも変わらない |
| 狭い端末 (M41) | 端末の大きさ (20×5〜200×60。`W` = 0・1・65,535 も) とペインの木の組の性質試験で、上の不変条件が成り立つ。境目は、葉が 1 つのときの `W` = 37 / 38 と、中身がちょうど 15・30 になる幅。隠れる・戻る・分割で縮む・隠れたときのフォーカスの移りとメッセージの回数。**パネルを出したまま分割して、縮退していないのに `info.pane.collapsed` が出ない**。隠れている間の `Degraded` の項目と、開閉・フォーカスの操作 |
| `Resize` (M41) | パネル・タブライン・検索バーの出し入れを重ねても、TUI が `Resize` を送らない (`HeadlessFrontend` でも TUI でも `Frame.size` が同じ) |
| 位置 (M41) | タブラインと同時・検索バーと同時・ペイン 2 つ以上で、ハードウェアカーソル・副カーソル・見出し・区切り・本文のクリックとドラッグが `surface_origin()` の分だけずれる。全角の文字がパネルの境にまたがらない。幅危険書記素の名前の行が、変化したときに行全体で出し直される |
| フォーカス (M41) | パネル → オーバーレイ → 閉じるとパネルへ戻る。パネル → 検索バー → 閉じると編集面。検索バー → パレットからファイルツリーへ → 検索バーが閉じている。ペインが 1 つのときも、本文のクリック・`Esc` で編集面へ戻る。`Esc` の順 (警告 → パネル → 読込の中止)。パネルの間の `Text` (全角・複数書記素)・`Paste`・遅れて届いた `ClipboardContent` で、文書の `Revision` が変わらず、知らせが 1 回出る。`Query::Windows` の focus が `Frame.focus` と同じ |
| 選択 (M41) | 選択の項目が消えた後の `Enter`・窓の外の選択での `Enter` が、別のファイルを開かない。窓が 0 行のときのキー |
| マウス (M41) | 行・見出し・空きの左 `Down` の対象、境の上では何も渡さない、ホイールが core に届く、渡さない操作。Frame の後に一覧が替わったときの古い `PanelRowId` と、閉じたパネルへの入力を捨てる。ドラッグの途中でパネルが出入りしたとき、今の幾何で続く (PANE-12 (j) の (7) と同じ) |
| 見た目 (M41) | 無色の段と ASCII の縮退を重ねても、選択・フォーカス・除外・開閉が文字で分かる。長い名前・深い階層 (`depth` = 65,535 も)・全角の名前・制御文字と双方向制御を含む名前 |
| 確認 (M42) | `confirm_room` の約束 (eve-tui の試験)。CFD-6 の不変条件の性質試験 (`n` と `r ≥ 3` の組)。数百セルの引数・改行や双方向制御を含む引数・空の引数・前後と連続の空白・タブ・全角空白・「続き」や「引数 1/1」で始まる引数・100 個の引数。見せ終える前・選択肢が入らない幅・3 行に足りない大きさでは、`Enter` でもアクセラレータでも実行できない。送った後のリサイズと、確認の置き換わり。待ちの 300 ms の間と後。確認の後の実行ファイルの差し替え (今回だけ・覚えるの両方) |
| モード (M43) | 幅を 20 列まで縮めてもモードの項目が残る。カーソルの形が終了とパニックで戻る。`Block` のとき全角の文字の先頭のセルを指す。複数カーソルの主と副の区別 |

**退けた案と理由**

| 案 | 理由 |
|---|---|
| core は希望の側と大きさだけを渡し、frontend がパネルを配置する (v0.5 までの §8.1) | 出し入れのたびに `Resize` の往復と 1 反復の遅れが要り、ヘッドレスと TUI で列が変わり得る。ペインの最小 (core が持つ) と隠す判断を frontend が二重に持つ。タブラインは core が引く形で動いている |
| ペインが 2 つ以上のときに、パネルの中身を 15〜20 列に抑える | 式が複雑になる。「縮めてから隠す」で足りる |
| マウスで行番号を渡す | 一覧のジョブの結果で行がずれると、押した行と違うファイルを開く |
| `PanelModel` に平たい `rows` / `footer` / `badge` を置く | 検索結果やチャットが別の形の行を要るときに、意味の変更になる (C2 で許されない)。`footer` などは、要るときに足せる |
| frontend に折り返させる (`CutPolicy::Wrap`) | 折り返した後の行数を core が知らず、「全部を見せ終えたか」を判定できない。折り返しの位置を使って別の行に見せる余地も残る。下限の幅で core が分ければ、描き方の規則が増えない |
| 確認に `[V] 全部を見る` を足し、別のオーバーレイで見せる | 見る画面と選ぶ画面が分かれ、見ずに選ぶ道が残る。確認の置き換わりと待ちの規則も増える |
| core が、frontend の実際の枠の幅を知って行を分ける | 配置は frontend が決める (§8.1 / §8.3)。下限だけを約束すれば、枠の形は自由のまま |
| 詳細のスクロールの位置を frontend だけが持つ | キーを解く core に位置が無く、ヘッドレスで試せない |
| `SpanText` (小さな文字列の型) に替える | S-27 の (10) で、確保に帰せる増分が基準の内側だった (10 の OQ-222) |

### 8.3 レイアウト責任

- 論理レイアウト (分割ツリー・比率) と **ペインのセル矩形** の計算は core (編集面サイズは `Resize` で受け取る)。v0.5 の M30 で、ペインの見出しの行 (`PaneFrame.bar`) と区切り (`Frame.dividers`) のセルも core が確保して Frame で渡す (frontend は矩形の隙間から推さない)。規則は 03 §9.9 の PANE-3 / PANE-4 / PANE-10。
- クローム (ステータスバー・メッセージ行・ヒントバー) の配置は frontend が決め、それを除いた残りのセル数だけを core に伝える (`Resize`)。検索バーと (v0.5 の) タブラインの行、(v0.6 の) **パネルの列** は、frontend が送るセル数に含め、core が出すときに引く (出し入れで `Resize` を送り直さずに済む。03 §9.9 の PANE-12、§8.2.1 の PNL-1)。引いた残りが **編集面** (`Frame.size`)。パネルの大きさと、狭い端末で隠す判断も core が持つ (PNL-2〜PNL-4。v0.6 の M37 で、パネルの配置を frontend に任せる形から改めた)。

### 8.4 境界型の契約と凍結段階

TUI と、ヘッドレスの消費者 (シナリオ・駆動 API・ヘッドレス参照レンダラ) が同じ境界型 (`eve-view`) を消費し、公開 crate の外部の消費者もあり得るため、境界型を **契約** として扱う (ADR-0030、確定)。**本節が契約規則の正本**。契約変更要求の運用 (Issue テンプレート等) は 11-dev-workflow。

**C3 までの運用** (2026-11-04 に改めた、確定 (ユーザー回答)。ADR-0030 の運用): 型レベルの防御 (下記) と `CONTRACT_VERSION` は v0.1 から入れ、下表の C0〜C2 の段階 (C2 の「追加のみ」の制限は M2 の完了時から、OQ-123) も守る。**`CONTRACT_VERSION` は C3 まで 0 に固定する** (変更ごとに上げない)。境界型を変える PR は、TUI と `HeadlessFrontend` (ASCII の Frame) を同じ PR で更新し、**`CHANGELOG.md` の Unreleased に `eve-view:` で始まる 1 行** で変更 (型と変更の種類) を記録する (利用者に見えない変更でも `changelog: none` にしない、11 §9.3)。`docs/contract-changes.md` は作らない。手続きと成果物のうち、契約変更要求の起票 (Issue・RFC)・Frame JSON ゴールデン・frontend-parity の CI ジョブは C3 までに作る。**改めた理由**: v0.1〜v0.2 で境界型を変えた PR は 14 件以上あったが、`CONTRACT_VERSION` は 0 のままで `docs/contract-changes.md` も作られず、版を上げる運用は守られていなかった。外部の消費者は C3 まで存在しない (同じリポジトリの消費者は同じ PR で直す) ので、版の番号を上げる利点は無く、変更の記録だけを残す。**現在の段階は C2** (v0.1 の M2 の完了時から)。`docs/ownership.toml` の `eve-view` の `stage` も C2 にする。

**型レベルの防御 (v0.1 から)**

- `eve-view` の enum は v0.1 から `#[non_exhaustive]` にする (frontend の `match` に既定の腕を強制し、変種の追加を非破壊にする)。**struct は C3 で付ける** (提案、OQ-177): 外部の消費者は C3 (TUI 完成時のレビュー) まで存在せず、それまでの消費者 (eve-tui・`eve-testkit`・`eve-host`) は同じリポジトリにあって、フィールドの追加は §8.4 の C1 / C2 の手続きで同じ PR で直せる。struct に v0.1 から付けると、他 crate からの構築がすべて `Default` / ビルダー経由になり、テストの組み立て (Frame の期待値、`Capabilities` のプリセット等) の手間が C3 まで続く。C3 では全 struct に付け、構築を `Default` / ビルダー経由に切り替える。例外は緊急の端末復元に渡す平文の型のうち `RawTermHandle` と `TermRestoredFlag` で、C3 の後も公開フィールドのタプル struct のまま他 crate (eve-tui) から直接作る (§9.2)。`eve-view` 以外の公開型 (`eve-host` の `HostMsg` 等) も同じ規則に従う。
- frontend は `match` に必ず既定描画 (`_ =>`) を持つ。意味的 UI モデルに新しい変種を足すときは、公開リポジトリの消費者 (TUI とヘッドレス参照レンダラ) の描画を同じ PR に含める。既定描画は、知らない変種を何も描かずに受ける (パニックしない)。`#[non_exhaustive]` の変種の中身は消費者から読めないので、Confirm / List に退化させて描くことはできない (v0.3 の M16 で改めた、04 §16)。
- `pub const CONTRACT_VERSION: u32` を置く。C3 で 1 にし、以降の契約の変更ごとに上げる (C3 までは 0 に固定。上の「C3 までの運用」)。Frame JSON (と、実装後は駆動 API の `initialize`) に含める。
- frontend 固有の挙動は `Capabilities` か `[frontend.<name>]` 設定で表現し、core に「TUI なら」のような frontend 別の分岐を書かない。TUI 固有の表現 (罫線・記号) は 04 に置き、core の文書に書かない。

**凍結段階**

| 段階 | 時期 | 許す変更 | 必要な手続き | 成果物 |
|---|---|---|---|---|
| **C0 流動** | v0.1 の M1 (ヘッドレス core) 完了まで | 何でも (ただし §8.2 の骨格は維持) | core 内で完結 | — |
| **C1 二重消費** | v0.1 の M2 (TUI 表示)。消費者は TUI とヘッドレスの Frame 消費者 (シナリオの ASCII Frame・ヘッドレス参照レンダラ。契約テストの Frame JSON は後の版、駆動 API は v0.2 以降) | 追加・変更可。ただし **すべての消費者を同一 PR で更新** | PR の説明に変更内容を書く (契約変更要求の Issue の起票は C3 までに作る、上の「C3 までの運用」) | 変更ごとに `CHANGELOG.md` に `eve-view:` の 1 行 (`CONTRACT_VERSION` は C3 まで 0) |
| **C2 ソフト凍結** | v0.1 の M2 の完了時 (M3 の端末に依存する部分を始める時点。08 §2.2、OQ-123) | **追加のみ** (`#[non_exhaustive]` 型への変種・`Option` か既定値の決まったフィールド (変種の中を含む) の追加)。削除・意味の変更は不可 | 破壊的変更は PR で core と各消費者の担当が合意する (RFC の手続きは後の版) | 全シナリオの ASCII Frame のスナップショット。後の版で Frame JSON ゴールデンを全シナリオで固定 (契約テスト) |
| **C3 契約版 1** | **TUI 完成時のレビュー** (OQ-151。v0.1 のリリースゲートにしない、ADR-0039。v0.1〜v1.0 は C2 を維持し、`CONTRACT_VERSION` は 0 のまま) | C2 と同じ。`CONTRACT_VERSION = 1` を固定し、以降の追加はマイナー扱い | 破壊的変更は契約版 2 として並行期間を置く (直近 2 版を eve-host / 駆動 API が受理。外部の消費者があるときは公開側のリリース 2 回分以上、12 §4.2) | — |

- **C2 を M2 の完了時にする理由**: M2 で TUI が v0.1 のすべての UI 部品 (パレット・プロンプト・確認・検索バー・メッセージ行。バッファ一覧とヘルプは v0.2) を一度描くので意味的モデルの不足は M2 で出尽くす。その後の M3 以降は文字コード・保存・検索で Frame は変わらない。
- **予約型を C2 の対象から外す** (提案、OQ-178): v0.1 で生成も発火もしない予約の型と変種 (`Proposal` / `ProposalItem` / `Hunk` / `HunkState` / `HunkFlags` (§10.2.1)、`EditSummary` / `EditDelta` (§10.1)、`EditorEvent` と `Query` の予約の変種 (§10.1)、`OverlayModel::Diff`) は、最初の利用者 (v1.L の AI・LSP、v0.2 以降の駆動 API) の前に形を検証できないのに、M2 の完了時の C2 で「追加のみ」に凍結されると、形の誤りを直すのに破壊的変更の手続きが要る。そこで、予約の型は `eve_view::unstable` モジュール (`#[doc(hidden)]`) に置き、C2 / C3 の凍結の対象外とする (`CONTRACT_VERSION` も上げずに変えてよい)。既存の型の予約の変種 (`EditorEvent::SelectionChanged` 等・`OverlayKind::Diff`) は変種名だけを残し、中身の型は `unstable` の型を指す。最初の利用者の版でその型を `unstable` から通常の位置に移し、そこから凍結の対象にする。代替は「型を置かず名前だけを予約する」(本文の型の定義を文書だけに残し、コードには最初の利用者の版で入れる。10 の OQ-178)。**パネルのモデル** は `unstable` に置かれないまま v0.5 まで来たので、v0.6 の M41 で通常の位置に新しく作る (形は M37 で決めた §8.2.1。下の「v0.6 で足す型の凍結」)。
- **v0.6 で足す型の凍結** (v0.6 の M37): §8.2.1 の型・変種・関数は、足してから **v0.6.0 の RC の凍結まで** は C1 と同じ扱いにする (消費者 (TUI と eve-testkit) を同じ PR で直し、`CHANGELOG.md` の `eve-view:` の行を書けば、形を変えてよい。先に §8.2.1 を直す)。凍結から C2 の対象にする。v0.5 までの型は、その間も C2 のまま。理由: 最初の利用者 (M41〜M43) の実装が終わる前に凍結すると、形の誤りを直すのに破壊的変更の手続きが要る (予約型を C2 から外したのと同じ考え)。
- **外部の消費者の追従** (ADR-0038): 契約変更要求は **公開リポジトリの消費者 (TUI とヘッドレス参照レンダラ) を同一 PR で更新** し、外部の消費者は並行期間内に追従する。1 つの消費者の都合だけで破壊的変更を入れない。
- **C1 で潰しておく破壊的変更の候補**: `PaneFrame.hit` の粒度、`CursorPlacement` の形状・IME 候補窓位置、`OverlayModel::List` のスクロール位置、`StatusModel` 項目の優先度 (省略順)、アクセシビリティ用に編集面の論理行テキストを Span から再構成できるか。
- **CI の検査** (後の版。v0.1 は `HeadlessFrontend` の ASCII Frame のテストを置く): frontend-parity ジョブと Frame JSON ゴールデン (`CONTRACT_VERSION` の更新を伴わない変化は失敗)。parity は全ヘッドレス統合シナリオを TUI (仮想端末 `VirtualScreen`) と `eve-testkit` のヘッドレス参照レンダラの 2 つで実行し、編集面のセル占有 (`CellOccupancy`) を比較する (クロームは差があってよい)。TUI が Frame を忠実に描いていること (幅・継続セル・スタイルの段) と、Frame がレンダラ非依存に解釈できることを確かめる。詳細は 09。

## 9. イベントループとスレッドモデル

### 9.1 スレッド一覧 ([ADR-0006](10-decisions.md#adr-0006-スレッドモデルと-async-境界))

| スレッド | 所有者 | 役割 | 生成時期 | 版 |
|---|---|---|---|---|
| メイン (Editor ループ) | eve-host | `Editor` の唯一の所有者。メッセージ処理・コマンド実行・Frame 生成・描画出力 | 起動時 | v0.1 |
| 入力 | eve-tui | 端末からブロッキングで読み、正規化・Text の集約をして `HostMsg::Input` を送る | 起動時 | v0.1 |
| `io` ワーカー | eve-host (JobSpawner) | ファイル読込・デコード、保存、metadata、外部変更チェック、起動時の退避の走査 (`RecoveryScan`、§9.3) と置換途中の痕跡の走査 (`LeftoverScan`)、ワークスペースのルートの検出 (`WorkspaceRoot`。v0.5 の M31、03 §12.7.1) を **直列** に実行 | 起動時 | v0.1 |
| `bg` ワーカー | eve-host (JobSpawner) | 検索、Undo の実体化 (§14.1 MR1)、E3 の置換の ChangeSet の構築 (`ReplaceUnmappable`)、すべて置換と改行コードの変換の ChangeSet の構築 (`ReplaceAll` / `ConvertEol`)、テキスト変換の ChangeSet の構築 (`TextTransform`、v0.5 の M34)、クリップボードの文字列化 (`Effect::SetClipboard` の `Handle`。JobRequest ではなく Host の作業として `HostTasks::spawn_host_task` (§4.4) でこのキューに積み、結果は core に返さずに `ClipboardProvider` に渡す、§6.3)、スワップ書出し (v0.2。`FileSystem` Port を `SaveOptions { private: true, state_file: true, expected: Expect::Any, .. }` で使う、§11.2.1)、「退避先に保存」の書出し (`WriteRecovery`。I/O を伴うが `io` ではなくこのワーカーで `FileSystem` Port を使う。§9.3、03 §9.7 (e))、ワークスペースの走査・ファインダの照合・横断検索・候補の一覧の解放 (`WorkspaceScan` / `FinderMatch` / `WorkspaceSearch` / `ReleaseCandidates`。v0.5 の M31。走査と横断検索は I/O を伴うが `bg` で `FileSystem` Port を使い、ディレクトリ 16 個ごとに積み直して譲る。OQ-103、03 §12.7.7)。新しい要求が来たら同種の古い要求をキャンセルする。例外: Undo の実体化はキャンセルしない。`WriteRecovery` は古い要求を取り消さない (利用者の操作ごとに 1 回書く)。スワップは書込中のものをキャンセルせず、完了後に **最新の Snapshot で 1 回だけ** 再実行する (待っている要求は文書ごとに 1 つに畳む。書きかけのスワップを残さない) | 最初の bg の作業で遅延生成 | v0.1 |
| ログ | eve-host | warn 以上のログをファイルへ書く | 最初の warn 以上のイベントで遅延生成 | v0.1 |
| 構文のレーン (`syntax`) | eve-host (JobSpawner) | 構文の解析と色付け (`JobKind::Parse`、03 §16.3) だけを走らせる専用のワーカー 1 本。`bg` を使う検索・すべて置換に色の反映を待たせない (S-27 の (7))。スタックは **128 MiB** (文法の再帰のため。根拠は ADR-0015 の条件 1。予約だけで、物理メモリは使った分)。始めた解析は最後まで走らせ、止めるのは文書を閉じたときと累計の時間の上限だけ (条件 2)。**終了のときに待たない** (join しない。`eve-stdin-job` と同じ扱い。C の解析の中では取消しが効かないことがある)。作れなければ構文の色なしで動かす。C のコードの中断・スタックのあふれは `catch_unwind` で捕まえられず、緊急退避を通らない (§11.2.2、01 §4.6) | 構文の色付けが有効で、最初の対象の文書ができたときに遅延生成 | v0.6 (M40) |
| 外部コマンドの実行 (使い捨て) | eve-platform (`ProcessRunner`、05 §2.6) か eve-host (M42 の仕様の PR で決める) | 外部コマンド (FR-709 / 710) 1 回ごとに作り、子の入力の書込と 2 つの出力の読取を並行に行う。同時に実行するのは 1 つ。S-28 の試作では Windows が 4 本 (実行 1 本と入出力 3 本)、Unix が `poll` の 1 本。取消しは子が動いている間だけ 50 ms ごとに見る。`io` / `bg` を塞がない。ADR-0006 の改訂の (2) | 外部コマンドの起動ごと (動いていない間は無い) | v0.6 (M42) |
| 標準入力の読込 (`eve-stdin-job`) | eve-host (JobSpawner) | `JobKind::OpenStdin` (03 §9.2.2) だけを走らせる専用のワーカー。パイプが閉じない間も `io` (他の文書の読込・保存) と `bg` を止めないため、`io` / `bg` に載せない。ジョブが終わると終わる。**終了のときに待たない** (join しない。§9.6。今の `ThreadJobSpawner` の drop はレーンごとに最大 1 秒待つ (`crates/eve-host/src/workers.rs` の `JOIN_WAIT`) ので、このワーカーをレーンとして作るなら「このレーンは待たない」とする)。ADR-0006 の改訂 (OQ-219 の 8) で認めた例外 | `evoeditor -` で起動し、標準入力が端末でないときだけ (プロセスで 1 回) | v0.4 (M25) |
| 標準入力の読取 (`eve-stdin`) | eve-platform (`StdinSource` の実装) | 私有のハンドル / fd (§4.4 の `StdinSource` の注記) から標準入力を読み (Unix は停止の自己パイプと一緒に `poll` で待ってから `read(2)`、Windows は `ReadFile`)、チャンクを深さ 4 のチャネルで受け手 (`eve-stdin-job`) に渡す。読取の中で止まっていても取消しが効くように、ジョブとは別のスレッドにする (入力スレッドと同じく、読むだけのスレッド)。止めるときは OS ごとの方法で起こし (Unix は自己パイプ、Windows は `CancelSynchronousIo`、05 §9.1 / §9.2)、自分でハンドル / fd を閉じて終わる。**終了のときに待たない**。ADR-0006 の改訂 (OQ-219 の 8) で認めた例外 | `StdinSource` を作るとき (Host。`evoeditor -` で標準入力が端末でないとき) | v0.4 (M25) |
| シグナル / コンソールハンドラ | eve-host (受信の OS API は eve-platform の Host 部品。コンソールハンドラのスレッドは OS が作る) | シグナル・コンソールイベントを受け、緊急退避を直接書いてからメインへ通知し、必要なら置換中フラグを待って端末を緊急復元する (§9.6、時間は §11.2.1) | 起動時 (OS 依存) | v0.1 (Windows のコンソールハンドラ)。Unix のシグナルは macOS / Linux を出荷する版 (Linux の受信スレッド `eve-signal` は eve-platform の `signals` が作る。v0.2 の M7、05 §11.1) |
| 終了時のスワップの片付け (使い捨て、`eve-exit-clean`) | eve-host | 正常終了のときに、残ったスワップを消す ([03 §10.2](03-core-design.md))。状態ディレクトリが応答しないと終われなくなるので、メインは最大 2 s だけ待って先へ進む ([03 §9.7.1](03-core-design.md) の (c)) | 片付けるスワップがある正常終了 (プロセスで 1 回) | v0.6 |
| クリップボード取得 (使い捨て) | eve-host | `Effect::RequestClipboard` ごとに作り、`ClipboardProvider` の取得 (ブロックし得る) を呼んで `InputEvent::ClipboardContent` を送って終わる (§6.3)。所有者ウィンドウのスレッドとは別 | `RequestClipboard` ごと | v0.1 |
| クリップボードの所有者ウィンドウ (Windows) | eve-platform | メッセージ専用ウィンドウ (`HWND_MESSAGE`) を作ってメッセージループを回し、`WM_DESTROYCLIPBOARD` 等を処理する (05 §8.2) | 最初の `SetClipboard` / `RequestClipboard` で遅延生成 | v0.1 |
| クリップボードのコマンドの入出力 (使い捨て、Unix) | eve-platform (`clipboard::cmd`) | クリップボードの書込・取得のスレッドの中で外部コマンド (`wl-copy` 等) を起こしたとき、その標準入力へ書き・標準出力を読む (05 §8.3)。呼び出し側は子プロセスの終了を 2 s まで待ち、過ぎたら子を止める | 外部コマンドの起動ごと | v0.2 (M7) |
| 緊急の端末復元 (使い捨て) | eve-platform (`emergency_restore` の中) | 受信スレッドの代わりに描画先へ復元のバイト列を書き、コンソールのモードを戻す (§9.6)。書込が止まっても受信スレッドは最大 200 ms で先へ進む | 非対話終了でメインが終わらなかったとき (プロセスで 1 回) | v0.1 |
| セッション終了通知 (Windows) | eve-platform | **非表示のトップレベルウィンドウ** (メッセージ専用ウィンドウではない) で `WM_QUERYENDSESSION` / `WM_ENDSESSION` を受け、緊急退避を起動する (ベストエフォート、§11.2.1)。`WM_QUERYENDSESSION` ごとに使い捨てのスレッド (`eve-session-query`) を作り、そこで退避を書く (メッセージループは待たずに戻る。05 §11.2) | 起動時 (専用スレッドで作り、起動経路をブロックしない) | v0.2 (M9d) |
| ファイル監視 | eve-platform (notify) | 変更通知を `HostMsg::Fs` へ送るだけ (待ち合わせは core の期限で行い、Host の待機がそれを待つ。debouncer の crate は使わない。05 §12.2)。notify が watcher ごとに 1 本作り、evoeditor は watcher をプロセスに 1 つだけ作る。登録・解除の OS の呼出しは `io` のワーカーで行う (Host の作業、§4.4 の `HostTasks::spawn_io_task`。v0.5 の M33) | 最初の監視の登録で | v0.5 |
| 非同期ランタイム | eve-host が起動、eve-lsp / eve-ai が使用 | tokio (専用スレッド、少数ワーカー)。LSP の stdio、HTTP ストリーミング | 必要時 | v1.L |

- **ワーカーは固定 2 本** (ADR-0006、確定。v0.5 の再評価 (OQ-103、S-26) でも固定 2 本のままと確定 (ユーザー回答、2026-11-21))。標準入力の読込 (v0.4 の M25) は、例外として (ADR-0006 の改訂、OQ-219 の 8。確定 (ユーザー回答、2026-11-13))、`evoeditor -` のときだけ専用のワーカー `eve-stdin-job` と読取のスレッド `eve-stdin` を足す (上の表。閉じないパイプで `io` を止めないため。汎用のワーカーは増やさない)。R11 (§4.3) の例外の一覧にも載せた。v0.6 では、構文のレーン `syntax` 1 本 (M40) と、外部コマンド 1 回ごとの使い捨てのスレッド (M42) を足す (ADR-0006 の改訂、2026-12-03。上の表。`io` / `bg` の 2 本は変えない)。`deps-policy.toml` の `thread_spawn.allowed_files` と `clippy.toml` の理由の文は、スレッドを作るコードと同じ PR で直す (08 §2.5 の M25 の (8))。保存が検索に待たされないことは `io` と `bg` の分離で満たす。検索は 1 スレッドでも 1 GB/s 出るので v0.1 では並列化しない。優先度付きプールと rayon は、v0.5 の横断検索 (OQ-103) と v0.6 の構文の解析 (S-27。専用のレーンにした) の両方で検討し、採らない。`JobSpawner` の形は変えないので後から差し替えられる。
- **`bg` のキューの順序**: 高い方から `WriteRecovery` (保存の失敗の後に利用者が選んだ退避。データ保全、P1) → `Materialize` (§14.1 MR1。会計外のメモリを持つ時間を短くする) → `ReplaceUnmappable` / `ReplaceAll` / `ConvertEol` / `TextTransform` (v0.5 の M34) (と v0.2 の `Swap`) → 検索 (`Search` / `SearchFrom` / `SearchLines`。v0.5 の M31 のワークスペースのジョブ `WorkspaceScan` / `FinderMatch` / `WorkspaceSearch` / `ReleaseCandidates` も同じ段) の順に先頭へ積み、同じ段の間は投入順とする (提案、OQ-198)。検索は 1 MiB ブロックを処理するごとに、続きを自分でキューに積み直して譲る (長い全件検索が上の段のジョブを待たせない)。検索の中での優先 (可視範囲を先に、等) は 03 §12 が決める。`ManualJobSpawner` の `run_jobs()` も同じ順で実行する (§4.4)。
- **`io` ワーカーが OS の呼出しで止まったとき** (提案、OQ-179): `io` は 1 本なので、ネットワーク共有の応答が無い等で 1 つのジョブが OS の呼出しの中で止まると、開く・保存・走査がすべて止まる (取消しは呼出しから戻るまで効かない)。そこで Host は `io` ジョブに **監視時間** (5 s。定数) を設ける。ワーカーはジョブを始めるときに (JobId, 開始の Tick) を原子変数に書き (Mutex は使わない、MR9)、Host は待機の期限にその監視の期限を加えて (§9.2 の `wait_deadline`)、超えていたら (1) `HostReport::IoJobStalled { job }` で core に知らせ (§5.4)、(2) そのワーカーを **切り離し**、(3) 新しい `io` ワーカーを作って、キューに残るジョブをそちらで続ける。切り離したワーカーは、止まっていたジョブの結果 (終端を含む) を送り終えたら次のジョブを取らずに終わる。止まっていたジョブは失敗にしない (保存なら置換が後で完了し得る。ジョブ表の行は残り、終端の結果が届けば通常どおり採否を決める、§9.3)。切り離したワーカーが残っている間に新しい `io` ワーカーも止まったら、それ以上は作らない (同時に切り離しておくのは 1 本まで)。R11 の「作業スレッドは固定 2 本」は **「同時に有効なのは 2 本」** と読み替える (切り離した 1 本は数えない)。代替は、`FsKind::Network` (§4.5) と分かった文書のジョブだけを専用の 3 本目のレーンに載せる案 (最初の `metadata` までは分からない) (10 の OQ-179)。
- **スレッドのパニック**: ワーカーはジョブ単位で `catch_unwind(AssertUnwindSafe(|| run_job(..)))` で包み、パニックを `JobResult::Failed { err: JobError::Panic }` に変換して **そのジョブの終端の結果** として送る (ジョブの失敗として通知し、ワーカーは次のジョブへ進む)。パニックの前に `emit` 済みの非終端の結果 (`Progress`・`Identity`・`SearchHits { done: false }` 等) は届いたまま有効で、core は `Failed { Panic }` を受けた時点でジョブを終える。終端の結果を `emit` した後にパニックした場合、`Failed { Panic }` は「終端の後に届いた結果」として破棄される (§9.3。ログには残る)。Host の作業 (`HostTasks::spawn_host_task`) も同じく包み、失敗として扱う (クリップボードは書込失敗のメッセージ)。**パニックフックはどのスレッドでも端末に触れない**: ワーカーが `run_job` (と Host の作業) を実行している間はスレッドローカルの印 `IN_JOB` を立て、印が立っているスレッドのフックは **ログ (クラッシュログではなく error のログ) だけを書き、`HostMsg::Fatal` を送らない** (上の `catch_unwind` で回復するため)。メイン以外で `IN_JOB` が立っていないスレッド (入力スレッド等) のフックはメインへ `HostMsg::Fatal` を送るだけで、緊急退避は書かず (退避の「1 回だけ」の CAS にも参加しない、§11.2.1)、**退避と端末の復元はメイン (Host) が `Fatal` を受けて行う**。メインのパニックは `catch_unwind` で捕まえた後に Host が退避と復元を行う (§11.2)。入力スレッドの終了 (パニック・読取不能) は Fatal として扱い、緊急退避 (§11.2) してから終了する。
- **共有の禁止**: ワーカーとメインの間で Mutex を共有しない (メッセージのみ)。ワーカーのパニックでロックが poison されることを防ぐ。例外はログで、それも専用スレッドへのチャネルにする。

**v0.2.0 の実装との差** (2026-11-05 に突き合わせた。仕様の意図 (保存・退避が検索に待たされない、作業スレッドを増やさない) を残し、v0.3 で実装を合わせるか仕様を改めるかを決める):

| 仕様 | v0.2.0 の実装 | 扱い |
|---|---|---|
| `bg` に載せるもの: 検索 (`Search` / 単発の検索)、Undo の実体化、`ReplaceUnmappable` / `ReplaceAll` / `ConvertEol` / `TextTransform` の構築、スワップの書出し、`WriteRecovery`、クリップボードの文字列化 | `bg` は検索 (`Search` と単発の検索 `FindNext`)・すべて置換 (`ReplaceAll`)・1 件置換の確かめ (`ReplaceOne`) だけ (`FindNext` と `ReplaceAll` は v0.4 の M24 の (3) で `io` から移した。先着順の `bg` で全件の走査の後ろに待たないよう、core が走っている `Search` を取り消して投げ直す、03 §12.3.1)。`ReplaceUnmappable`・`ConvertEol`・`Swap`・`WriteRecovery` と、仕様に無い種別 (`ReadTheme`・`ReadConfig`・`LastVersion`・`SwapRead`・`SwapRemove`・`SwapDiscard`・`LeftoverAct`) はすべて `io` (`eve-host` の `ThreadJobSpawner::is_bg`) | 振り分けを変えると振る舞い (順序と待ち) が変わるので、v0.3 の M16 で決める。特に `WriteRecovery` と `Swap` が `io` にあると、応答の無い保存の後ろで退避が待たされ得る (仕様が `bg` に置いた理由と逆) |
| Undo の実体化 (`Materialize`、§14.1 MR1) | 無い | 未実装。Undo の大きな削除を Slice で持つ版で入れる |
| クリップボードの文字列化は `bg` (`HostTasks`、§4.4) | 使い捨てのスレッド `eve-clip-write` | §4.4 の「v0.2.0 の実装との差」 |
| `bg` のキューの順序 (提案、OQ-198)、`io` の監視 (提案、OQ-179) | 無い (単純な FIFO。`io` の監視なし。v0.5 の M31 の段 4 から、区切って譲るジョブ (`JobStep::Continue`、§9.3) の続きをレーンの末尾に積む経路はある。段の順の並べ替えは無い) | 提案のまま。OQ の回答の後に入れる |


### 9.2 メインループ (擬似コード)

`eve-host` は、TUI のように **Host がループを回す形** と、**外部のループが Host を駆動する形** の両方を許す。前者は `Host::run()`、後者は `Host::step(msg)` を使う (ADR-0030、確定)。

```rust
// eve-host。frontend は Frontend trait を実装するだけ。
trait Frontend {
    fn init(&mut self, cfg: &FrontendConfig) -> Result<Capabilities, FrontendError>; // 端末の確認・初期化 (raw モード等、04 §14.1)・能力と色深度の判定 (04 §5.2a)。
                                                                                   // Host が設定を読んだ後、Editor を作る前に 1 回だけ呼ぶ (§9.5)。失敗なら起動エラー
    fn start_input(&mut self, tx: InputSink) -> Result<(), FrontendError>;     // 入力スレッド / イベント源の起動。tx は受信口への送信口 (下記の InputSink)
    fn surface_size(&self) -> CellSize;                                           // 編集面サイズ (最初の Resize 用)
    fn render(&mut self, frame: &Frame) -> RenderOutcome;                         // Done | SurfaceChanged{cols, rows} (SurfaceChanged は予約。v0.1 の TUI は常に Done)
    fn apply_effect(&mut self, eff: &Effect) -> EffectOutcome;                    // Handled | Unhandled (Host が処理: Quit, クリップボード等)
    fn restore(&mut self);                                                        // 端末復元 (どの終了経路でも)。EmergencyRestoreInfo.restored の CAS に勝ったときだけ行う (§9.6 手順 4)
    fn wake_after(&self) -> Option<Duration>;                                     // frontend 自身の時間で再描画が要るまでの待ち時間 (視覚ベルの復帰 (04 §6.9)。frontend は std の Instant で測ってよい)。
                                                                                   // Host は待ちの期限に加え、期限が来たら needs_render が偽でも render を呼ぶ。要らなければ None (ヘッドレスは常に None)
    fn emergency_restore_info(&self) -> Option<EmergencyRestoreInfo>;            // 受信スレッドが Frontend に触れずに端末を戻すための情報。Host が init の直後に 1 回取得して保持する。
                                                                                   // 端末を持たない frontend (ヘッドレス) は None
    fn suspend(&mut self); fn resume(&mut self);                                  // TUI のみ意味を持つ (ヘッドレスは no-op)
    fn reinit_terminal(&mut self);                                                // v0.4 の M25: 端末のモードを入れ直して次の描画を全面にする。標準入力を読み終えた (`StdinDone`) ときに
                                                                                  // Host が呼ぶ (03 §9.2.2。Unix は SIGCONT の再初期化と同じ経路。既定は何もしない)
    fn write_osc52(&mut self, text: &str) -> bool;                                // OSC 52 でクリップボードに書く (05 §8.1、v0.2)。書けたら true。既定の実装は false (端末を持たない frontend)
}

// Host が解決済み設定から作って Frontend::init に渡す。載せるのは frontend が読む公開キー (07 §5.0) だけ。
// フィールドの追加は Capabilities と同じ手続き (§7.1 / §8.4)。#[non_exhaustive] (struct なので C3 から、§8.4、提案、OQ-177)
struct FrontendConfig {                    // #[non_exhaustive]。v0.2.0 の実装は ambiguous_width と mouse の 2 つ
    // color_mode (theme.color_mode) と synchronized_output (ui.synchronized_output) は v0.2.0 の FrontendConfig に無い (v0.1 の案)。
    // 色深度の判定は eve-tui が環境変数から行う (04 §5.2a)。設定から frontend に渡す版で足す
    mouse: bool,                           // ui.mouse (v0.2、FR-307)
    ambiguous_width: u8,                   // view.ambiguous_width。Frame の文字列の幅は core が計算済み (§8.2)。frontend が使うのは、自分で足す装飾記号 (`…` 等) の幅と
                                           // 端末への出力の補正 (04 §4.7) の判断だけ
}

// 単一受信口のメッセージ (eve-host)。変種は最初の利用者の版で足す (v0.2.0 の実装は Input / Job / Signal / Fatal / Clipboard / ClipboardWriteFailed / Osc52 / Tick)。
// #[non_exhaustive] (外部の frontend・外部のループが変種の追加で壊れないように。外部のループで match するときは既定の腕を持つ)
#[non_exhaustive]
enum HostMsg {
    Input(WindowId, InputEvent),    // 入力スレッド (TUI)
    Job(Box<JobOutput>),            // io / bg ワーカー (§9.3)。大きいので Box で包む
    // Report(HostReport)           // Host の作業の結果を Editor::report に渡す (§5.4)。v0.2.0 の実装に無い (§5.4 の「v0.2.0 の実装との差」)。v0.3 で入れる
    Clipboard { token, result },    // クリップボードの取得 (eve-clip-read) の結果 (§6.3)
    ClipboardWriteFailed(ClipboardFailure), // クリップボードの書込 (eve-clip-write) の失敗。step が理由にして Editor::report(HostReport::ClipboardFallback) に渡す (v0.3。HostMsg::Report に置き換えるのは後)
    Osc52 { text, system_failure }, // OSC 52 で書く文字列 (05 §8.1)。step が Frontend::write_osc52 に渡す
    Fs(FsEvent),                    // v0.5 (ファイル監視)
    Service(ServiceMsg),            // v1.L (LSP / AI)
    Rpc(RpcRequest),                // 駆動 API (v0.2 以降、dev)
    Signal(SignalKind),             // シグナル・コンソールイベント・セッション終了 (§9.6)
    Fatal(FatalReason),             // 入力スレッドの死亡・非メインスレッドのパニック (§9.1)
    Tick,                           // run() の待機が deadline で終わった (メッセージなし)
}
enum StepOutcome { Continue, Exit(ExitCode) }

// Frontend::emergency_restore_info の戻り値。Send + Sync。eve-platform の Host 部品 emergency_restore(handle, bytes, saved_mode, restored) にそのまま渡す (§9.6)
struct EmergencyRestoreInfo {
    handle: RawTermHandle,          // 描画先の生ハンドル (Windows: 起動時に保存したコンソールの出力ハンドル、リダイレクト時は CONOUT$。Unix: 端末の fd)。
                                    // 型は整数の newtype `struct RawTermHandle(usize)` (下記)。ポインタ (HANDLE) ⇔ 整数の変換は eve-tui (作る側) と
                                    // eve-platform (emergency_restore の中) だけが行い、eve-host は整数のまま運ぶ (eve-host は unsafe を持たない、R5)
    bytes: &'static [u8],           // 先頭の CAN (0x18) + 復元の固定のバイト列 (04 §14.3)
    saved_mode: SavedTermMode,      // 起動時に保存したモード (Windows: 入出力の SetConsoleMode の値。Unix: termios)
    restored: TermRestoredFlag,     // 「復元済み」の原子フラグ。frontend が init で作り、自分の restore() と同じものをここで渡す。
                                    // Host はこれを受信スレッドに配り、emergency_restore に渡す。CAS (false → true) に勝った側だけが復元する (§9.6 手順 4)
}
// eve-view に置く平文の型 (OS の型を含まない)。eve-platform は eve-host を知らない (依存は host → platform) ので、
// eve-platform の emergency_restore と eve-tui の両方から見える eve-view に置く。EmergencyRestoreInfo 自体は eve-host
// RawTermHandle と TermRestoredFlag は §8.4 の #[non_exhaustive] の規則の対象外 (C3 の後も公開フィールドのタプル struct)。eve-tui が他 crate から
// RawTermHandle(h) / TermRestoredFlag(Arc::new(..)) で作るため。中身が OS の値の入れ物で、契約の変種・フィールドを足す型ではない
struct RawTermHandle(pub usize);
struct SavedTermMode(pub Box<[u8]>);             // 起動時のモードを不透明なバイト列で持つ (Windows は SetConsoleMode の値、Unix は termios。v0.2 の Linux で形を改めた。
                                                  // 中身を作るのも読むのも eve-tui と eve-platform だけで、core は触らない)
#[derive(Clone)]
struct TermRestoredFlag(pub Arc<AtomicBool>);     // eve-view に置く平文の型 (eve-tui と eve-platform の両方が使う)。メソッドは持たず、使う側が compare_exchange で立てる

impl Host {
    // 1 メッセージ (と溜まっている分) を処理し、Effect を実行し、必要なら 1 回描画する。外部のループで駆動する場合はそのループから呼ぶ。
    fn step(&mut self, frontend: &mut dyn Frontend, first: HostMsg) -> StepOutcome {
        let budget_end = self.clock.now().add(STEP_BUDGET);                      // 約 8 ms (Millis)
        self.editor.tick(self.clock.now()); self.sync_emergency();               // step の先頭: アイドル中に過ぎた deadline を先に処理する (§4.4)
        let mut next = Some(first);
        while let Some(msg) = next.take() {
            self.editor.tick(self.clock.now());                                   // 各メッセージの処理の直前: Editor の「今」をこのメッセージの受信時刻にする
            self.sync_emergency();                                                // (長いアイドルの後の入力が古い「今」で Undo 結合・検索の静止を判定しない)
            match msg {
                HostMsg::Input(w, ev)  => { self.editor.handle_input(w, ev); self.sync_emergency(); }
                HostMsg::Job(result)   => { self.editor.on_job_result(result); self.sync_emergency(); }
                HostMsg::Report(r)     => self.editor.report(r),                 // Host の作業の結果 (§5.4)。文書は変えない
                HostMsg::Fs(ev)        => self.editor.on_fs_event(ev),           // v0.5
                HostMsg::Service(m)    => self.editor.on_service_message(m),     // v1.L
                HostMsg::Rpc(req)      => self.drive.handle(&mut self.editor, req), // 駆動 API (§10.5、dev。v0.2 以降)
                HostMsg::Signal(s)     => return self.shutdown_noninteractive(frontend, s), // §9.6
                HostMsg::Fatal(f)      => return self.emergency_exit(frontend, f),
                HostMsg::Tick          => {}                                     // 下の tick で deadline を処理する
            }
            // 予算の判定は「次を取り出す前」に行う (取り出したメッセージを捨てない)。残りは受信口に残り、次の step で処理する
            if self.clock.now() >= budget_end { break; }
            next = self.inbox.try_recv().ok();
        }
        self.editor.tick(self.clock.now());                                       // 最後: 処理中に来た deadline を処理する (Editor の「今」の源、§4.4)
        self.sync_emergency();
        for eff in self.editor.drain_effects() {
            if frontend.apply_effect(&eff) == EffectOutcome::Handled { continue; }
            match self.apply(eff) {                                              // Host が実行する Effect (Quit・クリップボード等)
                Ok(Applied::Exit(quit)) => return self.exit_normally(frontend, quit), // Effect::Quit { code, rescue, stderr } (§6.3): rescue の退避 → restore →
                                                                                 // 置換中フラグが下りるまで待つ (§9.6) → stderr の行 (+ 退避の結果の行) を出す → exit
                Ok(Applied::Done)       => {}
                Err(e)                  => self.log_effect_error(e),            // 失敗しても step は続ける (`?` で抜けない)。利用者への通知が要るもの
                                                                                 // (クリップボード) は HostReport で core に渡す (その場なら report、bg の作業からは HostMsg::Report、§5.4 / §6.3)
            }
        }
        self.publish_events(self.editor.drain_events());   // 内部購読者・駆動 API への通知 (§10.1)
        // 描画の間引き (04 §4.4): 即時に描くのは、入力 (端末からのペーストを含む)、クリップボードからの貼り付けの結果 (取得の結果と、
        // 期限切れで内部レジスタから貼るもの)、ジョブの結果のうち進捗 (`JobResult::Progress`)・検索の途中経過 (`SearchBatch`) 以外
        // (読込・保存の完了・失敗・確認など)。それ以外 (進捗・途中経過、期限の処理) だけの変化は、直前の描画から 16 ms 未満なら描かず、render_due = 直前の描画 + 16 ms を待ちの期限に加える
        // (Host の状態。core は描画の時刻を知らない)。Frontend::wake_after の期限が来たときも描く
        if self.editor.needs_render() && self.render_allowed() || self.frontend_wake_due() {
            let w = self.window;                                                 // Host が持つ Window は 1 つ (v0.x)。複数の Window は v0.5 以降の拡張点 (下の箇条)
            if let RenderOutcome::SurfaceChanged { cols, rows } = frontend.render(&self.editor.frame(w)) {
                // 2 パス目 (v0.1 は型だけ予約し、この分岐は通らない、ADR-0039)。
                // v0.1 の TUI の render は常に Done を返し、端末のサイズ変化は入力スレッドから InputEvent::Resize で届く
                self.editor.handle_input(w, InputEvent::Resize { cols, rows });
                frontend.render(&self.editor.frame(w));
            }
        }
        StepOutcome::Continue
    }

    // Editor の状態を変える呼出しの直後に毎回呼ぶ (drain_events には依存しない、§11.2.1)。
    // Signal / Fatal で step を抜ける前に、処理済みのメッセージの分は必ずスロットに公開されている
    fn sync_emergency(&mut self) {
        for doc in self.editor.take_snapshot_updates() {
            self.emergency.set(doc, self.editor.emergency_snapshot(doc));    // 文書のスロットだけを差し替える (None は空にする)
        }
    }

    // 起動の後半 (§9.5): frontend.init(&self.frontend_config()) → frontend.emergency_restore_info() を保持 (§9.6)
    //   → Editor::new(ports, config, caps) → frontend.start_input(tx)
    //   → Resize (surface_size) → editor.open_initial_files(files, read_only, forced) (CLI のパス・--readonly・--encoding) → sync_emergency → 最初の Frame。
    //   init が失敗したら起動エラー (端末を変更していなければ復元は不要)
    fn start(&mut self, frontend: &mut dyn Frontend) -> Result<(), StartError>;

    // TUI の既定ループ
    fn run(&mut self, frontend: &mut dyn Frontend) -> ExitCode {
        if let Err(e) = self.start(frontend) { return self.startup_error(e); }
        loop {
            // 待機: 次のメッセージ or 次の deadline (キーシーケンスのタイムアウト、Undo 結合、スワップ。カーソル点滅なし)。
            // wait_deadline() = editor.next_deadline()・render_due (間引いた描画)・frontend.wake_after() の最も早いもの (どれも無ければ None)
            let first = match self.wait_deadline(frontend) {
                Some(d) => self.inbox.recv_timeout(d.saturating_sub(self.clock.now()).as_duration()).ok(), // Tick の差 (Millis、§4.4)。期限切れなら 0 でパニックしない
                None    => self.inbox.recv().ok(),                                                     // deadline なし: 無期限に待つ (NFR-204)
            };
            if let StepOutcome::Exit(code) = self.step(frontend, first.unwrap_or(HostMsg::Tick)) { return code; }
        }
    }

    // ── 外部のループから駆動するための API (X21。run() は使わない) ──
    // 次に step が要る時刻 (run() の wait_deadline と同じ値。editor.next_deadline・render_due・frontend.wake_after・io の監視の期限の最も早いもの)。
    // None なら、受信口にメッセージが来るまで step は要らない。外部のループはこの時刻に step(frontend, HostMsg::Tick) を呼ぶ
    fn wait_hint(&self, frontend: &dyn Frontend) -> Option<Tick>;
    // 他のスレッドが受信口にメッセージを送るたびに呼ばれる関数を登録する (InputSink とワーカー・受信スレッドの送信の直後)。外部のループは
    // これで自分の待機を起こし、自分のスレッドで step(frontend, HostMsg::Tick) を呼ぶ (step は Tick の後に受信口の残りを取り出して処理する)。
    // 送信したスレッドで呼ばれるので、短く・ブロックせずに終える (自分のイベントキューへの投函だけ)。複数のスレッドから同時に呼ばれる
    fn set_waker(&mut self, waker: Box<dyn Fn() + Send + Sync>);
}

// 受信口への送信口 (eve-host)。Frontend::start_input に渡す。std の mpsc の Sender を包む自前の newtype で、
// 公開面に std::sync::mpsc の型を出さない (受信口の実装を crossbeam 等に替えても Frontend の実装を壊さない)。clone して入力スレッドに渡してよい
#[derive(Clone)]
struct InputSink { .. }
impl InputSink {
    fn send(&self, ev: InputEvent) -> bool;              // 入力を HostMsg::Input(自分の WindowId, ev) で送る。Host が終わっていたら false
    fn send_msg(&self, msg: HostMsg) -> bool;            // 入力以外のメッセージを送る (入力スレッドの死亡の Fatal など)
}                                                        // v0.1 の案の Result<(), Closed> と set_waker の呼出しは v0.2.0 の実装に無い (set_waker は下の「v0.2.0 の実装との差」)
```

- **メッセージ受信口は 1 本** (`std::sync::mpsc` の受信側 1 つ、送信側を各スレッドに clone)。`select` が不要になり、依存も減る。公開面 (`Frontend::start_input`) には送信側を `InputSink` で包んで渡し、`std::sync::mpsc` の型を固定しない (上の擬似コード)。
- **受信口は上限なし・生産側で必ずまとめる** (ADR-0006 / ADR-0031): (1) 入力スレッドは連続する Text を 1 メッセージ (上限 64 KiB) にまとめる、(2) 進捗の送信は 10 Hz 以下、(3) 検索結果は 256 件または 20 ms ごとにまとめる、(4) debug ビルドでは受信口の滞留数を計測し 1 万件を超えたら警告する。
- **入力の合体**: 連続キー入力・ペースト・リサイズ連打は 1 フレームにまとめて描画する。
- **描画はメインスレッド**: TUI は 1 フレームを 1 回の `write` + `flush` で出力する。端末が同期出力 (DEC mode 2026) を支持する場合は使い、ちらつきを防ぐ (04 で詳細)。
- **アイドル時は完全停止**: deadline もメッセージもなければ無期限待機 (NFR-204)。カーソル点滅は端末に任せる。
- **`run()` は `start()` の後の `step()` のループとして実装する** (上の擬似コードのとおり。`run()` に固有の処理を書かない)。これで「外部のループから `step()` で駆動しても同じ動作になる」ことを構造で保証する。外部ループから `Host::step` を 1 メッセージずつ呼んで `run()` と **同じ Frame 列** になることを検査する契約テスト (`eve-testkit` の `SteppingHarness`、09 §3.4) は v1.0 までに入れる (v0.1 の毎 PR には入れない、ADR-0039)。
- **外部のループからの駆動 (X21)**: 外部のループ (他のアプリのイベントループ等) は `start` を呼んだ後、`set_waker` で受信口への送信のたびに起こしてもらい、`wait_hint` の時刻か起こされたときに `step(frontend, HostMsg::Tick)` を呼ぶ (自分で受信口を待たない)。`run()` は同じことを受信口の待機で行うので、両者は同じ Frame 列になる。
- **Host は `Send` でない**: `Ports.jobs` が `Rc` (§4.4) なので、`Editor` と `Host` は作ったスレッドから動かせない。v0.1 は「外部のループは Host を作ったスレッドで `step` を呼ぶ」規則とする。ループのスレッドが先に決まっていて Host をそこへ移したい組込みのために、`JobSpawner` の `Send + Sync` 版 (採番とキューの内部可変性を原子変数とチャネルにした実装) を `HostBuilder::jobs` で選べるようにし、`Ports.jobs` を `Arc` でも持てる形にする方針とする (提案、OQ-176。作るのは最初の組込みの利用者の版で、v0.1 は `Rc` のまま)。
- **`Frontend` trait へのメソッドの追加**: `Frontend` は外部の消費者も実装する trait (12 §4.1) なので、メソッドを足すときは **既定の実装付き** (何もしない・`None` を返す等) に限る。既定の実装の無いメソッドの追加は破壊的変更で、C3 (§8.4) の後は契約版を上げる手続きになる。
- **Window は 1 つ**: Host は `WindowId` を 1 つだけ持つ (`self.window`)。複数の Window (タブや別のウィンドウを持つ組込みの frontend) は v0.5 以降の拡張点で、そのとき Host は Window の表を持ち、描画を Window ごとに行う形に広げる (Editor の API は v0.1 から Window 単位なので変えない、§5.1)。v0.5 の分割は 1 つの Window の中の `LayoutTree` で、これには当たらない。

**v0.2.0 の実装との差** (2026-11-05 に突き合わせた。上の擬似コードの名前と形は一部を実装に合わせた。ここに残すのは、仕様の意図を残して v0.3 で実装を合わせるもの):

| 仕様 | v0.2.0 の実装 | 扱い |
|---|---|---|
| `HostBuilder` / `HostArgs` / `HostJobs` / `LogSink` による組み立て (下の「Host の組み立て」) | 無い。`Host::new(ports: Ports)` / `Host::with_channel(ports, (tx, rx))` で作り、bin が setter (`set_clipboard`・`set_rescue_writer`・`set_config`・`set_keymap`・`set_locale`・`set_user_theme`・`set_config_sources`・`set_log_path`・`set_system_encoding`・`set_initial_encoding`・`set_ssh_session`・`add_config_report`) を順に呼ぶ。設定の読込は bin が行う | v0.3 の M16 (STR-C3) で、setter をまとめた `HostInit` 構造体にした (`Host::with_channel(ports, (tx, rx), init)`、2026-11-07)。下の「Host の組み立て」を実装に合わせて絞り、`HostBuilder` / `HostJobs` / `LogSink` は後の版の案として残した。設定の読込は bin のまま |
| `Host::start(frontend)` / `run(frontend)` | `start(frontend, files: &[InitialFile], read_only)` / `run(frontend, files, read_only)`。`Editor` は `Host::new` の時点で `Capabilities::default()` で作り、`start` は `init` → `set_caps` → 端末の緊急復元の情報 → `set_viewport` → `open_initial_files` → `start_input` → 最初の描画の順 | 引数は実装に合わせた (v0.3 の M16、STR-C3 で見直した)。起動時に渡すものは `HostInit` に、開くファイルと `--readonly` は `start` / `run` の引数に置く (`HostInit` に移すと、外部のループが `start` を呼ぶときに渡す口が無くなるため) |
| `step` の `Signal` → `shutdown_noninteractive`、`Fatal` → `emergency_exit`、`apply(eff)` / `exit_normally` | `step` の腕の中に直接書く (退避 → 端末の復元 → 終了コード)。非対話の終了の待ち (置換中の計数・退避の完了) は bin (`main.rs`) に Windows と Unix で別に書いてある | 非対話の終了の待ちは v0.3 の M16 (STR-C1) で eve-host の `NonInteractiveShutdown` (時計と待ちを注入) に移し、試験を足した (bin は OS のコールバックの登録と終わり方だけ)。`step` の腕の形は上のまま |
| 描画の間引き: 入力・ペーストの結果だけ即時、ジョブの結果などは 16 ms に間引く | 間引くのはジョブの進捗 (`Progress`) と検索の途中経過 (`SearchBatch`) だけ。ほかのジョブの結果は即時に描く | **実装を正とした** (2026-11-06、PO。v0.3 の M15)。上の擬似コードの注釈を実装に合わせた (ジョブの結果のうち間引くのは進捗と途中経過だけ)。クリップボードからの貼り付けの結果は、間引く側にあって最大 16 ms 遅れ得たので、入力の結果として即時に描く側へ直した (2026-11-06、`fix/`)。04 §4.4 の表 (ジョブの結果で間引くのは検索件数・読込進捗) とも合う |
| `wait_hint` / `set_waker` (外部のループからの駆動、X21) | 無い | 未実装。外部のループから駆動する最初の利用者 (駆動 API・組込み) の版で入れる |

**Host の組み立て (`HostInit`、正本)**: 呼び出し側 (bin・テスト) が Port (`Ports`、§4.4) と `HostInit` を作り、`Host::with_channel(ports, (tx, rx), init)` で Host を作る (`Host::new(ports)` は受信口も `HostInit` も既定の短縮)。起動時に Host へ渡すものは `HostInit` の欄にまとめ、部品ごとの setter を作らない。設定・キーマップ・テーマの読込とログの準備は bin が行い、結果を `HostInit` で渡す。端末には触れない (端末は `start` の `Frontend::init` から、§9.5)。

```rust
// eve-host。すべて省略できる (Default は「何も渡さない」: 既定の設定・内部レジスタだけ・退避の書き手なし)
#[derive(Default)]
struct HostInit {
    initial_encoding: Option<Encoding>,                       // --encoding (FR-111)。start の open_initial_files に渡す
    config: Option<Config>,                                   // 解決済みの設定 (07 §5.0)。None は既定のまま
    config_reports: Vec<(String, Vec<Diagnostic>)>,          // 設定の診断 (表示名, 診断)。最初の Frame の後に出す (07 §4.3)
    user_theme: Option<(String, Option<Theme>)>,              // テーマファイルのテーマ (読めなければ None、07 §8.6)
    config_sources: Option<ConfigSources>,                    // config.reload が読み直す元 (07 §6)。v0.4 の M26 から locales: Option<FsPath> (言語ファイルの置き場、07 §17.4) を持つ
    keymap: Option<(String, KeymapFile)>,                     // keymap.toml (表示名, 中身)。診断は config_reports の後に積む
    locale: Option<Locale>,                                   // UI の言語 (07 §17.1)。v0.4 の M26 から言語の名前と補う同梱の言語を持つ形 (07 §17.4)
    catalog: Option<Arc<Catalog>>,                            // v0.4 の M26。選んだ言語の文言の表 (同梱の表にユーザーの言語ファイルを重ねたもの)。locale が Some のときだけ当てる
    locale_files: Option<LocaleFiles>,                        // v0.4 の M26。候補の言語・locales/・選んだ言語・そのファイルの起動時の (大きさ, 更新日時)。config.reload が比べる。locale が Some のときだけ当てる
    locale_reports: Vec<(String, Vec<Diagnostic>)>,          // v0.4 の M26。言語ファイル・言語の選択の診断。HostReport::LocaleDiagnostics で、キーマップの診断の後に出す (文言は同梱の表、config.reload でも残す)
    log_path: Option<String>,                                 // 設定の問題の要約に出すログの場所
    system_encoding: Option<Encoding>,                        // OS のロケール由来の文字コード (05 §6)
    clipboard: Option<Arc<dyn ClipboardProvider>>,            // 無ければ内部レジスタだけ。trait は eve-platform が定義し eve-host が再公開する
    rescue_writer: Option<Arc<dyn RescueWriter>>,             // 緊急退避の書き手 (下記)
    ssh_session: Option<bool>,                                // clipboard.osc52 = auto の条件。None は SSH_TTY / SSH_CONNECTION から
}
// 緊急退避 (と「保存を中止して終了」の退避) の書き手 (trait は eve-core が定義し、eve-platform が実装する)。受信スレッド・メインの catch_unwind から呼ぶ (§11.2.1)
trait RescueWriter: Send + Sync {
    fn write(&self, docs: &[Arc<DocSnapshot>], reason: RescueReason, received: Instant, budget: Duration) -> RescueOutcome;
        // ブロックするロックを取らない。期限 (received + budget。received は受信 (パニックは捕捉、Fatal はメインが HostMsg::Fatal を受けた) の時刻で、
        // 予算は §11.2.1 の「終了の順序と時間予算」の表のとおり受信から数える) を過ぎたら残りを書かずに manifest を complete = false で残して返す。
        // RescueOutcome は実際の退避先と、OS に渡した文書の数 (stored) と確定した文書の数 (written) (stderr.recovery.* の引数)。本文と manifest は本番と共用のシリアライズ関数で作る
    fn write_avoiding_state_dir(&self, docs: &[Arc<DocSnapshot>], reason: RescueReason, received: Instant, budget: Duration) -> RescueOutcome; // v0.6 の M36。状態ディレクトリが応答しないかもしれないときの write (§11.2.1 の「応答しない退避先」)。既定の実装は write
}
```

- **当てる順**: `Host::with_channel` は `HostInit` を Editor に次の順で 1 項目ずつ当てる (v0.2.0 の bin の setter の順と同じ): 設定 → テーマ (設定の `theme.name` の後) → 設定の読込元 → キーマップ → UI の言語 (と、同じ `StartupConfig` で文言の表 `catalog` と言語ファイルの事実 `locale_files`。言語を当てると同梱の表に戻るので、表は言語の後に当てる。`locale` が `None` なのに 2 つを渡すのは誤りで、debug ビルドの `debug_assert` が止める) → ログの場所 → OS の文字コード。設定の診断は `config_reports` → キーマップの診断 → `locale_reports` の順に積む。
- **部品の差し替え**: 下の表の部品は、呼び出し側が `Ports` と `HostInit` の欄に偽物を入れて差し替える (テストの Harness、09 §3.4)。ログの出力先 (`LogSink`) は v0.3 の実装に無い (ログは bin が開き、`HostInit` に載るのは場所の表示名だけ)。部品を作る手順まで Host が持つ builder (`HostBuilder`: 置換中の計数を渡して `fs` を作らせる、`HostJobs`、`LogSink`、設定の読込を Host に移す) は、駆動モードの `--fake-ports` (§10.5) か組込みの最初の利用者の版で `HostInit` を包む形で足す (§9.5 と OQ-176 の `HostBuilder` はその案)。

| 部品 | 本番 (既定) | テスト (`eve-testkit` の Harness) | `--fake-ports` (v0.2、§10.5) |
|---|---|---|---|
| Port (`fs` / `clock` / `jobs` / `paths`) | eve-platform / eve-host (§4.4) | `MemFs` / `ManualClock` / `ManualJobSpawner` / 一時ディレクトリの `Paths` | 左と同じ。`Paths` は **起動ごとに作る一時ディレクトリ** に固定する (`config_dir` / `state_dir` / `data_dir` をすべてその下にし、終了時に消す) |
| `ClipboardProvider` | eve-platform (Windows は Win32 API、§6.3) | `FakeClipboard` (失敗と遅延を注入、09 §3.4) | 記録だけの偽物 (システムクリップボードに触れない) |
| ログの出力先 (`LogSink`) | `state_dir` のログファイル (最初の warn で開く、§11.3、05 §7.3) | メモリ (テストが読んで本文が無いことを検査する、NFR-504) | 上の一時ディレクトリの中 |
| 緊急退避の書き手 (`RescueWriter`) | eve-platform の Host 部品 (`std::fs` で直接書く、§11.2.1) | `fs` と同じ `MemFs` に書く偽物 | 同左 (`MemFs` に書く) |

- **`--fake-ports` で偽物の書き手を使う理由**: 駆動モードの偽の文書は退避の対象になり得る (パニック・シグナル)。書き手が本番のままだと、偽の文書が実際の `state_dir/recovery/` に書かれ、次の通常の起動で `msg.recovery.found` が出てしまう。`Paths` を一時ディレクトリに固定し、書き手も `MemFs` に書く偽物にして、駆動モードが実際の状態ディレクトリに何も残さないようにする。
- **退避の往復をヘッドレスで検査できる**: 起動時の走査 (`RecoveryScan`) は `FileSystem` Port で読む (§9.3) が、本番の書き手は `std::fs` で書くので、`MemFs` の Harness では「書いた退避を次の起動で見つける」往復を検査できない。書き手の偽物が同じ `MemFs` に、本番と共用のシリアライズ関数で書けば、パニック → 退避 → 再起動 (同じ `MemFs` で Harness を作り直す) → `msg.recovery.found` の往復をヘッドレスで検査できる (09 §3.4)。本番の書き手の `std::fs` の部分 (所有者のみの DACL・2 段の書く順 (段 1 で fsync を呼ばず、段 2 で呼ぶ)・manifest の置き換え) は eve-platform の L0 テスト (fsync の関数を差し込んで、呼ばれる順と各版の manifest を確かめる) と kill テスト (段 1 の後・fsync の前の強制終了、09 §3.6 の `kill_before_rescue_sync`) で検査する。

### 9.3 ジョブとキャンセル

```rust
// eve-core が定義する。ジョブ本体 (デコード・エンコード・検索等) も eve-core の関数で、Host のワーカー (テストは ManualJobSpawner、§4.4) はそれを呼ぶだけ
struct JobRequest {
    id: JobId,                     // JobSpawner が単調増加の u64 で採番する (§4.4)
    doc: Option<DocumentId>,       // 対象の文書 (開くジョブも、先に作った Loading の文書を指す、03 §9.2)。文書に属さないジョブ (RecoveryScan) は None
    base: Revision,                // 渡した Snapshot の Revision (開くジョブは Loading の文書の Revision)
    kind: JobKind,
}

fn run_job(req: JobRequest, ports: &JobPorts, cancel: &CancelToken, emit: &mut dyn FnMut(JobOutput)) -> JobStep;
    // 依頼は値で受け取る (v0.5 の M31 の段 4 で `&JobRequest` から改めた): 積み直しの状態 (WorkspaceWalk) を複製せずに続きへ移し、
    // 解放するジョブ (ReleaseCandidates) の一覧を run_job の中 (= ワーカーのスレッド) で手放すため
enum JobStep { Done, Continue(JobKind) }  // v0.5 の M31 で足す (03 §12.7.2): 区切って譲るジョブ (WorkspaceScan / WorkspaceSearch、v0.5 の M33 の段 6 から io の ReadEditorConfig も、v0.6 から io の LeftoverScan も) は、1 区切りを終えると
    // 終端の結果を送らずに続きの JobKind (積み直しの状態を持つ) を返す。ワーカーのレーンはそれを **同じ JobId・同じ CancelToken のまま** 自分のキューの
    // 末尾へ積む (間に投入されたジョブが先に走る。JobSpawner::cancel は続きにも効き、取り消されていれば続きを積まずに Failed { Cancelled } を送る)。
    // ManualJobSpawner も同じく続きを自分のキューの末尾に積み、run_jobs() はキューが空になるまで、run_one() は 1 区切りだけ回す (走査の途中の状態を
    // 決定的に作れる)。ほかのジョブは Done だけを返す。v0.2.0〜v0.4 の実装の Lane は単純な FIFO で、ジョブが続きを積む経路が無い
    // (エディタ内の検索は core が取り消して投げ直す、§9.1 の「v0.2.0 の実装との差」)。この経路は M31 の段 4 (03 §12.7.9) で eve-host と一緒に入れた
    // (レーンの不変条件は crates/eve-host/src/workers.rs のモジュールの説明の (I1)〜(I4): 続きを積む前に届いている投入をすべて手元の列に移し、
    // 続きを返した時点で取り消されていれば積まずに Failed { Cancelled } を送る。この積み直しと取消しの規則は JobStep::requeue にまとめ、
    // レーンと ManualJobSpawner が共通に使う。JobStep は #[must_use] で、続きを捨てると終端の結果が届かないことを型で知らせる)。
    // 1 つのジョブを実行する。結果はすべて emit で送る (進捗・検索結果のように 1 つのジョブが複数の結果を送る種別がある)。
    // 最後に送るのは終端の結果 1 つ (Progress と SearchBatch 以外の変種。Search の終端は SearchDone)。cancel は長い処理の区切りで見る
    // (検索: 一定バイト毎、デコード・エンコード: チャンク毎)。立っていたら一時ファイル等を片付けて Failed { err: JobError::Cancelled } を送る。
    // 例外: OpenStdin (v0.4 の M25) は、開始前に立っていても、読込の途中で立っても StdinDone { end: Stopped } を送る (読んだところまでを開く。03 §9.2.2)
    // 保存 (Save) では main は取り消すとき常に cancel を立て、見るかどうかはジョブが決める: 見るのは乾式走査・metadata / 開く・
    // 置換の前の書込 (一時ファイル・事前バックアップ) だけで、ReplaceFileW の呼出しの開始以降と直接上書きの上書きの開始 (05 §4.4 手順 6) 以降は見ずに
    // 完了まで進めて Saved (または失敗) を送る。手順 5d で InPlacePattern により直接上書きへ切り替わったジョブも同じで、本書込のエンコーダは
    // ChunkError::Aborted を返さない。Port から SourceFailed が返り、原因が ChunkError::Aborted か事前バックアップの段での cancel なら Cancelled に写す (§4.5 の「取消し」)
    // パニックはワーカーが catch_unwind(AssertUnwindSafe(..)) して Failed { err: JobError::Panic } を終端として送る。それまでに emit 済みの
    // 非終端の結果は有効のまま。ワーカーのスレッドは run_job の実行中だけ印 IN_JOB を立て、パニックフックは Fatal を送らずログだけ書く (§9.1)

enum JobKind {                     // Port は持たない (run_job が JobPorts から取る、§4.4)。#[non_exhaustive]。
                                   // io / bg の振り分けは eve-host の JobSpawner の実装が決める (下の「io」「bg」は仕様の意図。v0.2.0 の実装は Search だけが bg で、v0.4 の M24 の (3) から FindNext と ReplaceAll も bg、§9.1 の「v0.2.0 の実装との差」)
    Open     { path: FsPath, opts: OpenOptions,
               known_ids: Vec<KnownFileId> /*v0.5 の M31: 投入した時点の文書のうち信頼できる識別を持つもの { path, file_id }。古い識別の確かめ (03 §12.7.6 の 0) に使う。再読込・開き直しは空*/ }, // io
    OpenStdin { opts: OpenOptions },                                                                  // v0.4 の M25 (03 §9.2.2)。OQ-219 の 8 (ADR-0006 の改訂) により io でも bg でもなく専用のワーカー eve-stdin-job (§9.1)。
                                                                      // JobPorts.stdin から ReadChunks を取って読む。opts は forced (--encoding)・user_read_only (--readonly)・
                                                                      // default_eol・huge_file_warn_bytes (上限)・long_line_threshold だけを使い、read_only_requested を立てて読む (確認を出さない)。
                                                                      // CancelToken は「読むのをやめて、読んだところまでを StdinDone で返す」意味 (Failed { Cancelled } にしない)。
                                                                      // 取消しのときは Host が StdinSource::wake を呼んで待ちを起こす (§4.4)。partial は立てない。
                                                                      // core はジョブ表で Pending::Open とは別の種類 (Pending::OpenStdin) に持つ (03 §9.2.2)
    Save     { path: FsPath, snapshot: Snapshot, encoding: Encoding, bom: bool,
               escape: EscapePolicy /*不正バイトのエスケープ文字の扱い (Restore | AsText | Reject)。core が TextFormat::save_escape_policy で決める (03 §8.3 / §8.3.1。v0.4 の M23 から、Restore は書く文字コードが escape_encoding と同じときだけ)。
                                      v0.1 の案の pua: PuaEscapeMode は、実装 (eve-encoding の EscapePolicy) に合わせて M23 の仕様の PR で改めた*/,
               escape_merge_ok: Option<EscapeMergeApproval> /*v0.4 の M23: エスケープ文字のつながり (03 §8.3.1) の承認 (このまま保存)。つながりを見つけたら、
                                       結果 (件数・先頭 100 件・全件のダイジェスト) がこれと同じときだけ止めずに書き、違えば何も書かずに JobResult::EscapeMerge を返す。承認があっても区切った確認 (ii) は行う*/,
               preserved: PreservedMap /*v0.4: 保存を始めた時点の保持方式の記録の版 (渡した後の編集の影響を受けない。03 §8.6 E2 / §8.7.1)。
                                         書く文字コードが文書の文字コードと同じで、保持が効いている (PreserveStatus::Active) ときだけ表を渡し、ほかは空 (記録を使わない)*/,
               expected: Expect, strategy: SaveStrategy, clear_readonly: bool /*FR-116*/, create_link_target: bool /*FR-106*/ }, // io。
                                                                      // 保存点の履歴ノードはジョブに渡さず、core が投入時にジョブ表 (Pending::Save) に持つ
    Metadata { path: FsPath, purpose: MetaPurpose, known_ids: Vec<KnownFileId> /*v0.5 の M31: SaveAsTarget だけが入れる (Open と同じ)。ほかは空*/ }, // io
    ReplaceUnmappable { snapshot: Snapshot, encoding: Encoding, escape: EscapePolicy /*Save と同じ*/, preserved: PreservedMap /*v0.4: 元のバイト列を書く記録の範囲は置換の対象にしない (03 §8.6 E2)*/ },  // bg。03 §8.6 E3 の置換: 全文に E1 の照合を走らせ、表現不能の全件から ChangeSet を作る
                                                                      // (ISO-2022-JP の保存での半角カナ → 全角カナ、それ以外 → `?`)
    ReplaceAll { snapshot: Snapshot, query: SearchQuery, replacement: String }, // bg。03 §12.5 のすべて置換: 全一致から ChangeSet を直接作る (一致は保持しない)。
                                                                      // v0.4 の M24: io から bg へ移した ((3))。同一視で当たった件数も返す ((5)、03 §12.3.1 / §12.4.1)。
                                                                      // 探さなかった・重すぎて打ち切ったら SearchLimited を返す
    ConvertEol { snapshot: Snapshot, eol: LineEnding },              // bg。03 §8.4 の改行コードの変換: `eol` 以外の改行をすべて `eol` に置き換える ChangeSet を作る
    TextTransform { snapshot: Snapshot, op: TransformOp, ranges: Vec<ByteRange> }, // bg (v0.5 の M34)。`TRANSFORM_SYNC_BYTES` (1 MiB) を超えるテキスト変換 (03 §15.8 の TXT-6) の
                                                                      // ChangeSet を作る。TransformOp = Upper | Lower | SortAscending | SortDescending | TrimTrailing。ranges は対象 (Range・行のブロック。全体なら 1 つ)。
                                                                      // Pending::busy_doc に入れる (監視の読み直し・再読込と重ねない)。保存時の変換 (FR-216) はジョブを持たず、保存の投入の直前に同期で当てる (03 §9.3.1)
    Search   { snapshot: Snapshot, query: SearchQuery, from: ByteOff, max_matches: usize, count_limit: u64 }, // bg。全件の走査: from の行から末尾まで、続けて先頭から
                                                                      // (行をまたぐ検索語は文書の先頭から末尾まで。from 以降の最初の一致を first_after で知らせる、03 §12.3.1)。
                                                                      // 一致を SearchBatch で順に返し SearchDone で終わる。保持は max_matches 件、数えるのは count_limit 件まで
    ReplaceOne { snapshot: Snapshot, query: SearchQuery, from: ByteOff, range: ByteRange, replacement: String }, // bg。v0.4 の M24 の (3):
                                                                      // 1 件置換の対象の確かめ (重い検索語・上限の無い検索語・大きな窓、03 §12.3.1 の「置換」)。
                                                                      // from から選び始め、range.start で始まる一致が range そのものなら置換文字列を返す
    FindNext { snapshot: Snapshot, query: SearchQuery, from: ByteOff, forward: bool,
               resume: Vec<ByteOff> /*v0.4 の M24: 正本の走査を始められる位置 (再開の位置・今の一致の終端、昇順)。行をまたぐ検索語だけが使う*/ },
                                                                      // bg。単発の検索 (03 §12.2 の search.next / prev)。全件の Search とは別に 1 つだけ
                                                                      // v0.4 の M24 の (3) で io から bg へ移した。探さなかった・重すぎて打ち切ったら SearchLimited を返す。
                                                                      // bg は先着順なので、FindNext・ReplaceAll・ReplaceOne を投げるときは走っている Search を取り消し、
                                                                      // その後ろに同じ条件の Search を投げ直す (全件の走査の後ろで待たない、03 §12.3.1)
                                                                      // 同じ (Revision, 起点, 向き) の単発が走っている間は取り消さない (連打の回数は main が数える。03 §12.3.1)
    // SearchLines (可視範囲の行検索) と Materialize (§14.1 MR1) は v0.2.0 の実装に無い (§9.1 の「v0.2.0 の実装との差」)
    // ── ワークスペース (v0.5 の M31。03 §12.7。細目と結果の型は 03 §12.7.1〜§12.7.7) ──
    WorkspaceRoot { explicit: Option<FsPath> /*--workspace*/, args: Vec<FsPath> /*位置引数 (`-` を除く)*/, cwd: FsPath, markers: Vec<String> },
                                                                      // io。起動時に 1 回、起動時のパスを開くジョブの後ろに積む (03 §12.7.1、規則は 07 §12.1)。doc は None
    WorkspaceScan { root: FsPath, exclude: Arc<ExcludeConfig>, generation: u64, walk: Option<Box<WorkspaceWalk>> /*積み直しの続き*/ },
                                                                      // bg。ファインダの候補の走査。ディレクトリ 16 個ごとに自分を積み直す (03 §12.7.2)
    FinderMatch { chunks: Vec<Arc<[Candidate]>>, query: Arc<str>, top: usize, generation: u64 }, // bg。ファインダの照合 (03 §12.7.4)
    WorkspaceSearch { root: FsPath, query: SearchQuery, exclude: Arc<ExcludeConfig>, open_docs: Vec<OpenDocRef /*パス・canonical・FileId・file_id_unique・中身 (Snapshot か飛ばす印)*/>,
                      max_file_size: u64, max_lines: usize, generation: u64, state: Option<Box<WorkspaceSearchState>> },
                                                                      // bg。横断検索 (03 §12.7.5)。区切りはディレクトリ 16 個・ファイル 64 個・中身 1 MiB・8 ms の早いほう。
                                                                      // 復号は読込と同じ判定の関数 (DetectOptions の既定) を使う (03 §12.7.5 の 3。M31 の段 7)
    ReleaseCandidates { chunks: Vec<Arc<[Candidate]>>, hits: Vec<WsHit> },              // bg。古い候補の一覧・横断検索の結果を bg で解放する (主スレッドで大きな一覧を drop しない、03 §12.7.2)。
                                                                      // 終端の結果は Released だけ。取消し (CancelToken・spawner の drop) を見ず、常に Released を返す
                                                                      // (run_job の入口の取消しの確かめからも外す。ManualJobSpawner の cancel もキューに残す)。
                                                                      // hits は横断検索の古い結果 (M31 の段 7 で足した。ファインダは空の Vec を渡す)
    Swap     { doc: Arc<DocSnapshot> /*1 文書分*/ },                                                  // bg (v0.2)。FileSystem::write_swap (§4.5) が置き場所を決めて書く
    SwapRead { entry: SwapEntry }, SwapRemove { entry: SwapEntry },   // io (v0.2)。他のプロセスが残したスワップの適用・破棄 (03 §10.3)
    SwapDiscard { doc: DocumentId, path: Option<FsPath> },            // io (v0.2)。自分のスワップを消す (03 §10.2)
    WriteRecovery { doc: Arc<DocSnapshot> /*1 文書分*/ },          // bg。03 §9.7 (e) の「退避先に保存」。I/O を伴うが io ではなく bg ワーカーで FileSystem Port を使う
                                                                      // (SaveOptions { private: true, state_file: true, expected: Expect::Absent, .. })。
                                                                      // ジョブは FileSystem::write_recovery (§4.5) を呼ぶ。その eve-platform の実装は §11.2.1 の緊急退避の書き手 (StateRescue) を
                                                                      // reason = "user_save"・予算 30 s で呼び、緊急退避と同じ形式 (<n>-<basename>.txt + manifest.toml) を同じ 2 段の書く順で
                                                                      // recovery/rescue/ の下の新しいディレクトリに書く (場所・名前 (05 §7.5 の名前の形)・created_at・代替の退避先は書き手が決める)。
                                                                      // 最後の manifest は予算に依らず fsync し、complete = true (全文書が written = true) で誤りが無い (最後の manifest の fsync の失敗を含む) ときだけ成功を返す
    RecoveryScan,                                                     // io。起動時に 1 回 (open_initial が投入する、§5.4)。FileSystem::list_recovery_dirs (§4.5) で前回までの退避を探す。
                                                                      // スワップ (list_swaps) も集める。
                                                                      // JobRequest の doc は None (文書に属さない。base は使わない。結果の採否は文書に依らない)
    LeftoverScan { walk: Option<Box<LeftoverWalk>> },                 // io (v0.6、Issue #704。v0.5 までは RecoveryScan の一部)。起動時に 1 回、RecoveryScan の後に積む。置換途中の痕跡
                                                                      // (list_orphan_backups・list_inflight、05 §4.6) を集める。利用者のボリュームを調べるので、応答しない共有で退避・スワップの案内を遅らせないように分ける。doc は None。
                                                                      // 記録を列挙した後と T 1 つごとに区切って譲る (JobStep::Continue。walk に途中の状態を持つ。最初の投入は None)。区切りごとに記録を列挙し直し、古い一覧を根拠に消さない
    LeftoverAct { leftover: Box<Leftover>, op: LeftoverOp },         // io (v0.2)。置換途中の痕跡の提案への答え (退避名を戻す・消す、05 §4.6)
    LastVersion { current: String },                                  // io (v0.2)。前回起動した版の記録 (last_version.toml) を読んで今の版と比べ、書き直す (FR-518、07 §18.8)
    ReadConfig { files: Vec<FsPath>, keymap: Option<FsPath>, locales: Option<(FsPath, Locale)> },        // io (v0.2)。config.reload の設定ファイルとキーマップの読込 (07 §6)
    ReadTheme { dir: FsPath, name: String },                          // io (v0.2)。テーマファイルを inherits の親までたどって読む (07 §8.6)
    // ── 設定と言語 (v0.5 の M33。07 §9.6 / §12.5 / §10.3) ──
    ReadLanguages { dir: Option<FsPath> /*<config_dir>/languages。--no-config は None*/, config: Vec<LanguageDef> /*config.toml の [[language]]*/,
                    workspace: Vec<LanguageDef> /*.eve/config.toml の [[language]]*/, precompile: bool /*起動時の 1 回のほか (config.reload・ワークスペース層が届いた契機) はジョブで正規表現まで組む*/,
                    workspace_files: Vec<String> },
                                                                      // io。起動時に、起動時のパスを開くジョブより前に積む (07 §9.6 の LANG-2)。config.reload でも積む。
                                                                      // 名前の順に *.toml を読み (256 ファイル・1 ファイル 256 KiB まで)、解析し、config の後に重ね、file_globs の glob を
                                                                      // 組んで、定義の集まり (Arc<LanguageSet>) と診断を返す (M33 の段 2 で決めた: 主スレッドで解析しない。WSC-2 と同じ形)
    PrecompileLanguages { set: Arc<LanguageSet>, workspace: Option<Arc<LanguageSet>>, workspace_files: Vec<String> },
                                                                      // eve-config の禁止事項のとおり主スレッドで組まない)、組めない値の診断を返す (07 §9.6 の段 2 の細目)。正規表現は
                                                                      // OnceLock に置くので、このジョブが組んでいる最中に主スレッドが同じ正規表現で判定すると、組み終わるまで待つ
                                                                      // (1 つにつき 1 ms 未満。組み終わっていなければ主スレッドが組む)
    ReadWorkspaceConfig { root: FsPath, conditions: Conditions /*07 §3.4 の COND-2*/,
                          safe_dirs: Vec<FsPath> /*workspace.safe_directories*/ },
                                                                      // io。WorkspaceRoot の結果の後と config.reload で積む (07 §12.5 の WSC-1)。read_checked で .eve/config.toml と .eve/keymap.toml を読み
                                                                      // (dir は <root>/.eve、links = NoFollowFromEve、safe_dirs をそのまま渡す。安全な場所の下かは Port が開いたディレクトリの最終のパスで決める、§4.5)、
                                                                      // 解析・条件の解決・検証までジョブの中で行い (WSC-2)、書かれた値と書いた所・キーの割当・診断を返す。分類 (07 §12.3) は主スレッドで重ねるたびに今のユーザー層と比べて行う。doc は None
    ReadEditorConfig { path: FsPath /*文書の開いたときの絶対パス*/, safe_dirs: Arc<[FsPath]>, walk: Option<Box<EditorConfigWalk>> },
                                                                      // io。文書の読込の完了・名前を付けて保存・config.reload で積む (07 §10.3 の EC-1)。上へ read_checked で .editorconfig を集めて読み
                                                                      // (dir は各祖先、links = Follow、safe_dirs をそのまま渡す)、解析と glob の照合までジョブの中で行い、当たったプロパティ (由来つき) と診断を返す。
                                                                      // 祖先 1 段ごとに区切って譲る (JobStep::Continue。walk に集めた途中の状態を持つ。最初の投入は None)。
                                                                      // 区切りの間に積んだ保存・読込が先に走り、取り消すと続きを積まない (07 §10.3 の EC-8。M33 の段 6 のレビューで足した)。
                                                                      // bg に移さない (横断検索・ワークスペースの走査の後ろで字下げが遅れないように)
}
struct OpenOptions {               // 開くジョブの指定 (Copy)。確認 (ConfirmAsk) の回答で立てて先頭から再投入する。前の回答で立てたものは引き継ぐ (選択肢の正本は 03 §9.2 の表)
    forced: Option<Encoding>,      // --encoding か「文字コードを指定して開く」(FR-111)。判定とバイナリ・UTF-32 の BOM の確認を行わない
    read_only_requested: bool,     // 確認 (HugeFile / Binary / UnsupportedBom / ManyInvalidBytes) で「読み取り専用で開く」を選んだ。以降の
                                   // Binary / UnsupportedBom / ManyInvalidBytes の確認を出さずに続ける (二重確認を避ける。下の表)
    user_read_only: bool,          // --readonly で開く (確認は通常どおり出す。文書には UserRequested を付ける)
    confirmed_large: bool,         // HugeFile の確認で「読み取り専用で開く」を選んだ (再び確認しない。HugeFile の選択肢は 読み取り専用で開く / 中止 の 2 つだけで、
                                   // 編集可で開く選択肢は無いので、立つときは read_only_requested も立つ)
    pending: ReadOnlyReasons,      // 開いた文書に付ける読み取り専用の理由 (§5.1) のうち、確認の回答で決まったもの。
                                   // 理由の保持場所はここだけにする (再投入で JobId が変わっても OpenOptions ごと引き継ぐので失われない)。
                                   // main は Complete を受けたら pending ∪ Complete.detected ∪ (meta から決まる理由、03 §9.6) を文書に付ける
    default_eol: Option<LineEnding>, huge_file_warn_bytes: Option<u64>, long_line_threshold: Option<usize>, // 開くときの設定の値 (07 §5)。None は既定値
    must_exist: bool,              // v0.5 の M31: パスが無ければ新規の文書にせず Failed { Fs(NotFound) } で終える。ファインダ・横断検索から開くときだけ立てる
                                   // (走査の後に消えたファイルを空の新規の文書にしない。03 §9.2 手順 2、§12.7.4)
    partial: bool,                 // v0.4 の M25: 先行表示 (JobResult::Partial) を送ってよい。core が新しく開く読込 (file.open・起動時のパス) のときだけ立てる。
                                   // 再読込・開き直し・OpenStdin では立てない。確認からの再投入は引き継ぐ (03 §9.2.1)
    // v0.1 の案の confirmed_invalid_bytes は置かなかった (ManyInvalidBytes の確認の回答は read_only_requested で表す)
}
enum SaveStrategy {                // 既定は Atomic { hardlink: Ask }
    Atomic { hardlink: HardlinkPolicy }, // write_atomic で書く。InPlacePattern (§4.5) なら同じジョブで乾式走査 → write_in_place に進む
    InPlace { backup: InPlaceBackup },   // 利用者が直接上書きを承認した再投入 (AtomicUnsupported の確認、ハードリンクの WriteInPlace)、
                                   // または file.save_strategy = "in_place" (07 §5.2) のとき core が最初から選ぶ (確認なし。保存先 T が存在するときだけ。
                                   // T が無ければ Atomic の新規ファイルの経路、05 §4.4)。いずれも乾式走査 → write_in_place
}
enum MetaPurpose {
    UnchangedSave,                 // 未編集の上書き保存の照合 (03 §9.3 手順 0)
    SaveAsTarget,                  // 名前を付けて保存の保存先の照合 (03 §9.7 (a) の CheckTarget)。v0.5 の M31 から metadata に加えて canonical のパスも返す
                                   // (保存先が無ければ親を canonicalize してファイル名を付けたもの。SAF-28、03 §12.7.6)
    ExternalCheck,                 // フォーカス復帰時・明示コマンドの外部変更確認 (v0.2、03 §9.5)
    WatchCheck,                    // v0.5 の M33: 監視のイベントを待ち合わせた後の照合 (03 §9.5.1 の WATCH-5)。結果の扱いだけが ExternalCheck と違う (確認を出さず、印を付ける)
}
enum ConfirmAsk {                  // 開くジョブが確認のために終了するときの理由 (03 §9.2)
    HugeFile { len: u64 },         // file.huge_file_warn_bytes 超 (FR-127)
    ManyInvalidBytes { encoding: Encoding /*判定した文字コード*/, permille: u32 /*sniff 範囲の不正バイトの比率 (‰)*/ }, // sniff 範囲の不正バイトが 1% 超 (03 §8.3、MR4)。
                                   // v0.1 の案の memory_factor (メモリを約何倍使うか) は持たない
    Binary,                        // バイナリの判定 (FR-115、03 §8.2 手順 4)
    UnsupportedBom { kind: UnsupportedBom /*Utf32Le | Utf32Be*/ }, // 対応しない文字コードの BOM (03 §8.2 手順 1 / §8.9)。選択肢は Binary と同じで、文言だけが違う
}
// v0.1 の案の DecodeError (UnknownEncoding / NotBuiltIn) と JobError::Decode は v0.2.0 の実装に無い。文字コードの名前は
// ジョブの外 (core のパレット・CLI の解析) で Encoding に解決してから渡すので、開くジョブがデコードを始められない場合は無い。
// 位置の一覧の上限 (v0.1 の案の LIST_MAX = 100) は eve-encoding の照合の側が持つ (結果の recorded / targets の長さ)

// 結果。HostMsg::Job(Box<JobOutput>) で届く。結果が属するジョブ (job) は JobOutput が持ち、JobResult の変種は中身だけを持つ
// (v0.4 の M21 から。それまでは全変種が job を持っていた。docs/review/v0.3-findings.md の STR-B5)。
// core はジョブ表 (jobs/) から (DocumentId, base Revision, 種別) を引いて下の採否表で採否を決める
struct JobOutput { job: JobId, body: JobResult }
// 変種は最初の利用者と同時に足す (#[non_exhaustive] 相当の扱い。境界型ではない)
enum JobResult {                   // #[non_exhaustive]
    // ── 開く (io、03 §9.2) ──
    Progress     { bytes: u64, total: u64 },                    // 50 ms 以内に最初の 1 回、以後 10 Hz 以下。OpenStdin (v0.4) は total = 0 を送り、最初のデータの進捗は間引かずに送る (空のファイルも total = 0 なので、大きさが分からないかは文書の種類で判定する、03 §9.2.2)
    Partial      { head: Text /*固定の先頭 (1 MiB まで、行の区切りで切る。全文の接頭辞)*/, format: TextFormat /*先頭の時点の形式。表示にだけ使う*/ },
                                                                // v0.4 の M25 (03 §9.2.1)。非終端。読込が 200 ms を過ぎても終わらないとき 1 回 (判定のやり直しの後は送り直す)。OpenOptions.partial が立った Open だけが送る
    NeedsConfirm { ask: ConfirmAsk }, // ジョブはここで終了 (下の「確認を待ってブロックしない」)
    Identity     { file_id: Option<FileId>, file_id_unique: bool /*path 自身を canonicalize できなければ false (03 §12.7.6 の 0)*/, canonical: Option<FsPath>, stale: Vec<KnownFileId> /*known_ids のうち、識別が今は違う文書 (主スレッドがその文書の file_id_unique を下ろす)*/ }, // 非終端。metadata と canonicalize の後、読込と確認 (NeedsConfirm) の前に 1 回 (03 §9.2 手順 2b、§12.7.6)。
                                                                // v0.1 の案にあったが v0.2.0〜v0.4 の実装に無かった (二重オープンの判定は、開くジョブの前に正規化したパスの文字列を比べるだけ)。
                                                                // **v0.5 の M31 で入れた** (SAF-28。名前を付けて保存の同一の判定と一緒に)。新規のファイル (NotFound) では NewFile の前に送る
    NewFile      { interrupted_save: Option<InterruptedSave> /*§4.5。残っていた保存中フラグ*/,
                   parent_missing: Option<FsPath> /*親フォルダが無い (FsErrorDetail::ParentMissing の dir)。msg.open.parent_missing を出す (03 §9.2)*/ }, // パスが存在しない
    Complete     { text: Text, format: TextFormat, meta: FileMeta, stamp: FileStamp, changed_during_load: bool,
                   preserved: PreservedMap /*v0.4: 保持方式の記録。ジョブが文書の位置に直し、読込の完了時の照合を済ませたもの (03 §8.7.1)。照合に失敗したら空で、状態は format.roundtrip.preserve (03 §8.1)*/,
                   detected: ReadOnlyReasons /*ジョブが内容から判定した理由。read_only_requested で確認を省いたときの Binary / InvalidBytes /
                                               StatefulEncodingWithInvalidBytes 等。どの理由をジョブが入れるかは 03 §9.2 / §9.6*/,
                   notes: OpenNotes /*{ redetected: Option<Encoding> (判定をやり直した結果), guess_unsupported: Option<&str> (対応しない文字コードと推定した名前、03 §8.2) }*/,
                   interrupted_save: Option<InterruptedSave> /*§4.5。存在するファイルでも、直接上書きの中断の痕跡があれば返す*/ },
    StdinDone    { text: Text, format: TextFormat, detected: ReadOnlyReasons /*Binary / InvalidBytes / StatefulEncodingWithInvalidBytes / LoadIncomplete*/,
                   preserved: PreservedMap /*保持方式の記録。ファイルと同じ関数で集める (上限を超えたら Overflow)*/,
                   bytes: u64 /*開いた量 (text に復号した元のバイト数。パイプに残った分・切った多バイト列は含まない。Stopped では受け渡し待ちの分を ReadChunks::next_ready で取り込んでから開く。Limit / Error では受け渡し待ちの分も含まない)。StdinDoc.bytes_read と「途中まで ({size})」の size*/,
                   end: StdinEnd /*Eof | Limit (上限) | Stopped (取消し) | Error(FsError) (途中の読取の失敗) | OutOfMemory (try_reserve の失敗。構築済みの分を返す)*/ },
                                                                // v0.4 の M25 (03 §9.2.2)。OpenStdin の終端 (取消しでもこれを返す)。meta・stamp・内容ハッシュ・interrupted_save を持たない
    // ── 保存 (io、03 §9.3) ──
    Saved        { report: SaveReport },
                                                                            // 保存点の履歴ノード・保存先のパスは core がジョブ表 (Pending::Save) に持つ。
                                                                            // 保存後の stamp は report.new_stamp
    Unmappable   { total: u64, recorded: Vec<Unmappable> /*先頭の位置*/, encoding: Encoding,
                   escapes_restored: u64 /*v0.4 の M23: この保存で元のバイトに戻したエスケープ文字の数*/,
                   escapes_unmappable: u64 /*v0.4: 表現不能になったエスケープ文字の数 (記録した先頭 100 件ではなく全件で数える。v0.3 までは先頭 100 件だけを見ていた)。
                                            どちらかが 1 以上なら E3 の「UTF-8 で保存」を、後者が 1 以上なら「置換して保存」を出さない (03 §8.6 / §8.3.1)*/ }, // 保存の表現不能 (03 §9.3 手順 5b)。何も書いていない
    EscapeMerge  { total: u64 /*つながりの件数*/, recorded: Vec<EscapeMergeAt> /*先頭 100 件*/, digest: u64 /*全件のダイジェスト (承認に写す)*/,
                   changed_chars: u64, changed_lines: u64, to_eof: bool /*開き直すと変わる範囲の合計 (本文の文字数と行数)。末尾まで閉じず、末尾で復号器に持ち越しが残れば to_eof*/ },
                                                                            // v0.4 の M23: エスケープ文字を戻したバイトが隣とつながる (03 §8.3.1 の「つながりの検出」。書く文字コード自身の BOM の並びが先頭にできる場合を含む)。
                                                                            // 承認 (escape_merge_ok) が無い、または結果が承認と違う保存で、乾式走査の段階で見つけたときだけ返す。何も書いていない (一時ファイルも作らない)。
                                                                            // core は ui.confirm.save.escape_merge で確認する (03 §9.7 (e))
    // EscapeMergeAt { char_index: u64 /*局所の復号で最初に違いが出たエスケープ文字の、本文の通し番号 (Unmappable と同じ数え方)。違いが直後の 1 単位で初めて出たときは並びの最後のエスケープ文字*/,
    //                 len_chars: u32 /*そこから直後の 1 単位の終わりまでの文字数。強調の範囲*/, decoded: String /*その範囲を局所に復号した文字列の先頭 16 文字 (無害化の前)*/ }
    // EscapeMergeApproval { total: u64, recorded: Vec<EscapeMergeAt>, digest: u64 /*全件 (位置・強調の範囲・局所の復号) のダイジェスト。XXH3-64*/ }
    //                 /*承認した結果。JobKind::Save の escape_merge_ok に入れる。ジョブは結果 (件数・先頭 100 件・全件のダイジェスト) がこれと同じときだけ止めない*/
    // ── metadata の照合 (io) ──
    Meta         { meta: FileMeta, stamp: FileStamp, canonical: Option<FsPath> /*v0.5 の M31: SaveAsTarget だけが入れる (03 §12.7.6 の 2)。ほかは None。SaveAsTarget では path 自身を canonicalize できなければ meta.file_id_unique を false にする*/, stale: Vec<KnownFileId> /*SaveAsTarget だけ。Identity と同じ*/ }, // MetaPurpose のいずれか (未編集の上書き保存の照合、名前を付けて保存の保存先、フォーカス復帰時の確認 (v0.2))
    TargetAbsent { err: FsError /*NotFound。detail に ParentMissing / DanglingLink*/, canonical: Option<FsPath> /*親を canonicalize してファイル名を付けたもの*/ },
                                   // v0.5 の M31: SaveAsTarget で保存先が無かった (Failed では無い保存先の canonical を運べないため。03 §9.7 (a) の 1b / 2 / 3、§12.7.6 の 2)
    // ── E3 の置換 (03 §8.6) ──
    UnmappableReplacement { changes: ChangeSet /*投入時の Revision の全文に対する置換*/,
                            targets: Vec<ReplaceTarget> /*位置・元の文字・置換後。先頭の一部。位置は投入時の Revision の座標*/,
                            counts: ReplaceCounts /*{ kana: u64 (半角カナ → 全角カナ), compat: u64 (互換文字 → CP932 の文字。03 §8.6 の置換先 (a')), question: u64 (`?` への置換) }。全件の内訳で、合計 kana + compat + question が対象の総数*/ },
                                                                            // core は置換前に対象の一覧を示し、承認後に Origin::System の Transaction として適用する
    // ── すべて置換・改行コードの変換 (03 §12.5 / §8.4) ──
    ReplaceAllDone { changes: ChangeSet /*投入時の Revision の全文に対する変更*/, count: u64 /*置き換えた一致の数*/,
                     folded: u64 /*v0.4 の M24 の (5): そのうち CP932 互換文字の同一視で当たった数 (03 §12.4.1。知らせを分ける)*/ },
    ConvertEolDone { changes: ChangeSet },                      // count = 0 (変更なし) なら changes は空で、core は文書を変えずに通知だけする
    TextTransformDone { changes: ChangeSet, sort_skipped_cr_lf: bool }, // v0.5 の M34。投入時の Revision の全文に対する変更 (変わらなければ空)。sort_skipped_cr_lf は CR と LF がつながるので並べ替えなかったブロックがある (03 §15.8 の TXT-3)
    // ── 検索 (03 §12.2) ──
    SearchBatch  { matches: Vec<ByteRange>,                     // 非終端。一定の件数・時間ごとにまとめる (§9.2)
                   first_after: Option<ByteRange> },            // v0.4 の M24: 起点 (Search の from) 以降の最初の一致。行をまたぐ検索語で、
                                                                // 保持の上限に依らず 1 回だけ送る (03 §12.3.1)
    SearchDone   { total: u64, count_limited: bool, truncated: bool, // Search の終端
                   resume: Vec<ByteOff> /*v0.4 の M24: 1 MiB ごとの再開の位置 (行をまたぐ検索語だけ)*/,
                   limit: Option<ScanLimit> /*v0.4 の M24: 探さなかった (TooLarge)・重すぎて打ち切った (TooHeavy) 理由。あれば total は 0 で、
                                              それまでに届いた一致は捨てる (03 §12.3.1 の「探さない場合」と「最悪の入力の上限」)*/ },
    FindNextDone { found: Option<(ByteRange, bool /*折り返して見つけた*/)> },
    ReplaceOneDone { insert: Option<String> },                  // v0.4 の M24: ReplaceOne の結果 (range が一致でなければ None)
    SearchLimited { limit: ScanLimit },                         // v0.4 の M24: FindNext・ReplaceAll・ReplaceOne が探さなかった・打ち切った (何も移らず、置き換えない)
    // ── スワップ・退避・痕跡 (03 §9.7 (e) / §10、05 §4.6) ──
    SwapWritten, SwapDiscarded, SwapRemoved, // v0.2。書いた Revision は core がジョブ表に持つ
    SwapRead     { body: SwapBody },                            // v0.2
    RecoveryWritten { path: FsPath /*実際に書いたディレクトリ (代替の退避先を含む)*/ }, // WriteRecovery の成功。core は info.save.to_recovery で示す (03 §9.7 (e))
    RecoveryFound   { dirs: Vec<RecoveryDirEntry> /*§4.5。空なら何も示さない*/,
                      swaps: Vec<SwapEntry> }, // RecoveryScan の結果 (io)
    LeftoversFound  { leftovers: Vec<Leftover> /*置換途中の痕跡の提案、新しい順。05 §4.6*/ }, // LeftoverScan の結果 (io。v0.6)
    LeftoverDone,                                            // v0.2
    // ── 設定・テーマ・版の記録 (v0.2、07 §6 / §8.6 / §18.8) ──
    ConfigRead   { config: Vec<ConfigFile>, keymap: Option<ConfigFile>, locales: Option<LocaleScan> },
    ThemeRead    { name: String, theme: Option<Theme>, reports: Vec<(String, Vec<Diagnostic>)> },
    LastVersionChecked { outcome: LastVersionOutcome },
    // ── ワークスペース (v0.5 の M31。型の細目は 03 §12.7.1〜§12.7.5) ──
    WorkspaceRoot { root: FsPath, source: RootSource /*Explicit | Dir | Marker | Cwd*/, dir_args: Vec<FsPath>, explicit_error: Option<FsError> /*--workspace を使えなかった理由*/ },
    ScanBatch    { generation: u64, chunk: Arc<[Candidate]>, unreadable_dirs: u64 }, // 非終端。WorkspaceScan の束
    ScanDone     { generation: u64, total: u64, truncated: bool },                    // WorkspaceScan の終端 (ルートが読めなければ Failed)
    Released,                                                                        // ReleaseCandidates の終端 (受け手は何もしない。v0.5 の M31 の段 4)
    FinderMatched { generation: u64, matched: usize, top: Vec<FinderHit> },
    WorkspaceHits { generation: u64, hits: Vec<WsHit>, progress: WsProgress },        // 非終端。WorkspaceSearch の区切りごと (結果の無い区切りは 100 ms ごとの進捗だけ)。
                                                                                     // WsProgress は files・hit_files・skipped_{large,binary,other}・unreadable_dirs (03 §12.7.5)
    WorkspaceSearchDone { generation: u64, progress: WsProgress, truncated: bool },   // WorkspaceSearch の終端
    // ── 共通 ──
    Failed       { err: JobError },
    // v0.1 の案の Identity は v0.5 の M31 で入れる (上の「開く」)。Materialized は v0.2.0 の実装に無い。ChangesBuilt は ReplaceAllDone / ConvertEolDone に、SearchHits は SearchBatch / SearchDone に分けた
}
enum JobError {                    // #[non_exhaustive]
    Fs(FsError),                   // §4.5。読込の途中の I/O 失敗も ChunkError::Io の FsError をそのまま入れる
    // 保存の表現不能は失敗ではなく結果 JobResult::Unmappable で返す (v0.1 の案の JobError::Unmappable / Decode は置かない)
    OutOfMemory { requested: u64 },// 利用者のデータ量で決まる確保 (読込用の事前確保、保存のバッファ等) の try_reserve が失敗した (§11.2.2)。プロセスは続ける
    Cancelled,                     // CancelToken が立った (§4.4)。キャンセルを表す唯一の結果
    Panic,                         // ワーカーの catch_unwind
    VerifyFailed,                  // v0.4: 保持方式の記録を渡した保存の確かめに合わない (03 §8.6 E2。記録が確認 (i) に合わない・表の不変条件に反する、
                                   // または出力の全体を同じ文字コードで復号しても本文にならない (確認 (ii))。実装の誤りへの備え)。何も書いていない。
                                   // v0.4 の M23 から、確認 (ii) はエスケープ文字を元のバイトに戻して書く保存 (escape = Restore) でも行い、エスケープ文字のつながり
                                   // (JobResult::EscapeMerge) で説明できる不一致は除いて突き合わせる (03 §8.3.1)。復号するのは書いた BOM を除いた出力。記録をもともと持たない文書
                                   // (保持の状態が NotApplicable) では、core は保持の状態を変えない (Document::abandon_preserved。03 §8.3.1)
                                   // core は文書の記録を全部捨てて「保持なし」にし、msg.save.verify_failed で示す (03 §8.7.1、04 §15.2)
}
```

**確認の回答と読み取り専用の理由 (`OpenOptions`)**: 確認の回答で付く読み取り専用の理由は `OpenOptions.pending_reasons` に入れて再投入する (付けるのは `Complete` を受けた main。選択肢の一覧の正本は 03 §9.2 の表、理由の変種と優先順の正本は 03 §9.6)。`read_only_requested` の値だけから理由を決めない。

| 確認 (`ConfirmAsk`) | 選んだ選択肢 | `OpenOptions` に立てるもの | `pending_reasons` に足す理由 | 以降の確認 |
|---|---|---|---|---|
| `HugeFile` | 読み取り専用で開く | `confirmed_large`、`read_only_requested` | `LargeFileViewer` | `Binary` / `UnsupportedBom` / `ManyInvalidBytes` は出さない。該当すればジョブが判定して `Complete.detected` に `Binary`、または `InvalidBytes` (ISO-2022-JP なら `StatefulEncodingWithInvalidBytes`) を入れる |
| `Binary` / `UnsupportedBom` | 読み取り専用で開く | `read_only_requested` | `Binary` | `ManyInvalidBytes` は出さない (不正バイトの理由はジョブが `detected` に入れる) |
| `ManyInvalidBytes` | 読み取り専用で開く | `confirmed_invalid_bytes`、`read_only_requested` | `InvalidBytes` (判定した文字コードが ISO-2022-JP なら `StatefulEncodingWithInvalidBytes`)。`LargeFileViewer` は付けない | — |
| `Binary` / `UnsupportedBom` / `ManyInvalidBytes` | 文字コードを指定して開く | `forced_encoding = Some(enc)` (`confirmed_invalid_bytes` は立てない) | — | 判定とバイナリ・UTF-32 の BOM の確認は出さない。指定した文字コードでも不正バイトが 1% を超えれば `ManyInvalidBytes` をもう一度出す |
| (確認なし) `--readonly` | — | (立てない) | `UserRequested` (`open_initial` が最初の投入で入れる) | 通常どおり |

- 新しい要求が古い要求を無効にする場合 (検索語の変更、可視範囲の変更) は古いジョブをキャンセルする (`bg` の例外は §9.1)。
- 結果は `JobId` 付きで返り、core はジョブ表から `(DocumentId, base Revision, 種別, キャンセル済みか)` を引いて、下の採否表で採用 / 破棄する。
- **ジョブ表の行の寿命**: 行は `spawn` で作り、**終端の結果 (§9.3 の `run_job` の注記) を受けた時点で消す**。`cancel` は行を消さずに「キャンセル済み」の印を付けるだけ (キャンセルの後にも終端の結果が 1 つ必ず届く)。終端の結果の後に届いた結果 (終端の後のパニックの `Failed { Panic }` 等) と、ジョブ表に無い `JobId` の結果は、どの種別でも破棄する (debug ビルドでは `debug!` ログ)。

**ジョブ種別ごとの結果の採否 (正本)**: v0.1 では写像 (§5.3 の (a)) を使わない。03 §17.2 はこの表を参照する (v0.5 以降の種別 (構文解析・横断検索) と v1.L の AI・LSP は 03 §17.2 が書く)。`Failed { err: Cancelled }` は **`Save` だけ** `info.save.aborted` (保存を中止した) を出し、他の種別では黙って破棄する (キャンセルした側が状態を持っている)。

| ジョブ (`JobKind`) | 結果 | Revision が base より進んでいたとき | 文書が閉じられていたとき | JobId がジョブ表に無い / キャンセル済み | 詳細 |
|---|---|---|---|---|---|
| `Open` | `Progress` / `Partial` (v0.4) / `NeedsConfirm` / `NewFile` / `Complete` / `Failed` | 起きない (`Loading` と `Partial` の文書は編集できない)。起きたら不変条件違反として破棄し `error!` ログ | 破棄 (閉じるときにキャンセル済み) | 破棄 | 03 §9.2 / §9.2.1 |
| `OpenStdin` (v0.4) | `Progress` / `StdinDone` / `Failed` (`Panic` だけ。読んだ内容は失う。確保の失敗は構築済みの分を `StdinDone { end: OutOfMemory }` で返す。03 §9.2.2) | 起きない (同上) | 破棄 (閉じるときにキャンセル済み。読んだ内容も捨てる) | キャンセル済み: **`StdinDone` を採用** (取消し (`Esc`) は「読むのをやめて開く」意味で、終端は `StdinDone { end: Stopped }`)。ジョブ表に無い: 破棄 | 03 §9.2.2 |
| `Save` | `Saved` / `Unmappable` / `EscapeMerge` (v0.4 の M23。どちらも何も書いていない。確認は結果の base Revision に対して出し、承認の時点で Revision が進んでいれば今の Snapshot で投入し直す、03 §8.3.1 / §9.7 (e)) / `Failed` (cancel の出どころ (`User` / `QuitAbort`) は core の `SaveChain` が持つ (`Saving.cancel_origin`)。ジョブ側は区別せず、どちらも `Failed { Cancelled }` を返す。出し分けは 03 §9.7) | **採用**: `history.saved` を `node` (Snapshot 取得時点のノード) にし、`disk_stamp` を `report.new_stamp` にする。保存後の編集は dirty のまま残る (§5.1)。名前を付けて保存は、ジョブ表 (`Pending::Save`) に持った保存先のパスで文書のパスを更新する (v0.2.0 の `Saved` は `canonical` / `meta` を持たない)。`Failed` も採用 (失敗の確認・メッセージを出す) | 文書には反映しない (破棄)。`Failed` はメッセージで示す (閉じる手順は保存の完了を待つ、03 §9.2) | キャンセル済み: **`Saved` は必ず採用** (書いた事実は取り消せない。左の列と同じ更新をする)。`Failed { Cancelled }` は `info.save.aborted` を出す。それ以外の `Failed` (`ReplacedMovedToBackup` / `InPlaceFailed` 等) も採用してメッセージを出す (退避パスを必ず示す)。ジョブ表に無い: 破棄 (終端の後) | 03 §9.3 / §9.7 |
| `Metadata` | `Meta` / `Failed` | `UnchangedSave`: 受け手は 03 §9.7 の `CheckingUnchanged`。Revision が進んでいたら結果を破棄し、現在の状態で保存を最初からやり直す (照合の間に dirty になったら書く必要がある)。`SaveAsTarget` / `ExternalCheck` (v0.2): 採用 (ディスク側の情報で、文書の Revision に依らない) | 破棄 | 破棄 (読むだけのジョブで、副作用が無い) | 03 §9.3 / §9.5 / §9.7 |
| `Search` / `FindNext` | `SearchBatch` / `SearchDone` / `FindNextDone` / `SearchLimited` / `Failed` | 破棄。入力が 300 ms 止まった後に可視範囲から再要求する | 破棄 | 破棄 | 03 §12.2 |
| `Materialize` (v0.2.0 の実装に無い) | `Materialized` / `Failed` | Revision では決めない: `SliceKey` の Slice がまだ履歴 (undo / redo) にあれば採用、無ければ破棄 | 破棄 | 破棄 (実体化はキャンセルしないので、通常は文書を閉じたときだけ) | 03 §6.5 |
| `Swap` (v0.2) | `SwapWritten` / `Failed` | 採用 (書いた Revision を記録するだけ。Revision はジョブ表が持つ)。待っている要求があれば最新の Snapshot で 1 回だけ再実行 | 破棄 | キャンセル済み: `SwapWritten` は採用 (書いた事実の記録だけ)。ジョブ表に無い: 破棄 | 03 §10.2 |
| `ReplaceUnmappable` | `UnmappableReplacement` / `Failed` | 破棄 (ChangeSet と一覧は base の座標なので適用しない)。E3 の確認は続いているので、現在の Snapshot で再要求する。一覧を示している間 (承認待ち) に Revision が進んだ場合も、承認の時点で照合して同じく再要求する | 破棄 | 破棄 | 03 §8.6 |
| `ReplaceAll` / `ConvertEol` | `ReplaceAllDone` / `ConvertEolDone` / `Failed` | 破棄し、現在の Snapshot で 1 回だけ再要求する。再要求の結果も古ければ適用せず `msg.search.replace_stale` / `msg.eol.convert_stale` を出す (入力が続いている) | 破棄 | 破棄 (検索バーを閉じた・同じ種別の新しい要求が来た) | 03 §12.5 / §8.4 |
| `TextTransform` (v0.5 の M34。テキスト変換 FR-214 だけ) | `TextTransformDone` / `Failed` | 破棄し、投入したときの対象の範囲 (`ranges`) をその後の ChangeSet で写像した範囲で、現在の Snapshot から 1 回だけ再要求する (今の選択は読まない)。写像した範囲が消えていれば (1 つでも) `msg.transform.target_gone`。再要求の結果も古ければ適用せず `msg.transform.stale`。`Failed` は `msg.transform.failed`。待つ間にその文書の再読込 (`Origin::Reload`) を始めたら、その時点でキャンセルして `msg.transform.target_gone` | 破棄 | 破棄 (同じ文書に新しい変換を頼んだ・再読込を始めた) | 03 §15.8 / §17.2 |
| `WriteRecovery` | `RecoveryWritten` / `Failed` | **採用** (書いた場所を `info.save.to_recovery` で示すだけで、文書の状態 (`saved`・dirty・format) は変えない)。`Failed` も採用して `msg.save.recovery_failed` を示す | **採用** (同じメッセージを示す。書いた事実と場所は文書が無くても利用者に要る) | キャンセル済み: **採用** (書いた事実は取り消せない。左の列と同じ)。ジョブ表に無い: 破棄 (終端の後) | 03 §9.7 (e) |
| `LeftoverScan` (v0.6) | `LeftoversFound` / `Failed` | **採用** (ディスク側の情報)。提案はスワップの提案の後に 1 件ずつ出す (05 §4.6)。`Failed` は何も示さない | **採用** (同上) | 破棄 (取り消すのは終了のときだけ。途中で取り消すと続きを積まず `Failed { Cancelled }`) | 03 §10.3 |
| `RecoveryScan` | `RecoveryFound` / `Failed` | **採用** (ディスク側の情報で、文書の Revision に依らない)。`dirs` が空でなければ起動時の退避の案内 (04 §15.2) を 1 回示す。v0.1 の案内は退避の中身 (manifest・本文) を読まず、名前と場所だけで決める (形式の版も見ない。形式不明・新しい版の形式の案内は v0.2 の復旧 UI、§11.2.1)。キーは、`kind = Emergency` の退避 (代替の退避先のものを含む) が 1 件以上あれば `msg.recovery.found`、`Rescue` だけなら `msg.recovery.found_rescue`。`{dir}` はそのキーの kind の退避のうち名前の UTC timestamp が最も新しい 1 件のディレクトリ **自身** の絶対パス (緊急退避は `recovery/` 直下、「退避先に保存」は `recovery/rescue/` の中、代替の退避先 (`alternate = true`) はさらに別の場所で、親が揃わないため親は示さない)。`{count}` は `dirs` の全件数 (両方の kind と代替の退避先を含む)。`Failed` は `warn!` ログだけで、利用者には示さない (案内は補助で、起動を妨げない) | **採用** (同上。走査は文書と無関係) | 破棄 (キャンセルしないので通常は起きない) | 03 §10.1 |
- **開く**: core はまず Document を `Loading` 状態で作成し (パスだけを持つ)、`metadata` → `canonicalize` → `FileId` による二重オープン判定 → 読込をすべて **`io` ジョブ内** で行う (ADR-0020)。メインスレッドでは `stat` もしない。
- **大きいファイルの読込**: ワーカーがチャンク単位でデコードし、進捗 (10 Hz 以下) を返す。core は開く操作から 50 ms 以内に進捗を表示し、読込中も入力に応答し、キャンセルを受け付ける (NFR-104、FR-122)。読込中は Document を `Loading` として扱う。先頭部分を読み取り専用で先に表示する `Partial` は v0.4 の M25 (`load_state` に値を足す。読込が 200 ms を過ぎても終わらないときだけ、ジョブが固定の先頭を `JobResult::Partial` で送る。03 §9.2.1)。標準入力 (`evoeditor -`、v0.4 の M25) は `JobKind::OpenStdin` を専用のワーカーで読む (03 §9.2.2)。16 MiB 以下はハッシュも同じジョブで計算する (§4.5)。読込用の事前確保は `try_reserve` (§11.2.2)。
- **保存**: 常に `io` ジョブで行う (Snapshot を渡す)。ジョブ内では、エンコードと黙示置換の照合 (§13.4、表現不能文字があれば書込前に中止して位置を返す、FR-112)、区分 B の確認 (v0.1、§13.4)、`SaveOptions.expected` による外部変更の照合 (FR-117)、`write_atomic` を行う。直接上書き (承認後の `write_in_place`、および `InPlacePattern` による自動の直接上書き) は、書く前に必ず乾式走査 (エンコード + 照合、書込なし) で表現不能の有無と出力長を確定する (§4.5)。保存のエンコーダ `SaveEncoder` (Snapshot と format から作り、`ReadChunks` を実装する) は `SaveEncoder::dry_scan(&snapshot, &format, cancel) -> Result<DryScan { out_len: u64 }, Unmappable { positions, total }>` (書き出さずに全文を encode + 照合し、BOM と ISO-2022-JP の終端エスケープを含む出力のバイト数を数える) と、同じ規則で 2 回目のエンコードをチャンクで供給する `SaveEncoder::new(snapshot, format)` を持つ。ジョブは `out_len` を `write_in_place` の `len` に、後者を `data` に渡す (`ReadChunks` に長さのメソッドは足さない。03 §9.3 の「乾式走査と出力長」)。**手順の順序と分岐の正本は 03 §9.3** (本書は要約)。保存中の編集は許可し、完了時に「Snapshot 取得時点の履歴ノード」を `history.saved` にする (§5.1)。
- **未編集の上書き保存** (確定 (ユーザー回答)、OQ-116): dirty でなく、かつディスク上のファイルが `disk_stamp` と一致する (照合は `io` ジョブで `metadata`) ときの上書き保存は **書き込まない** (「変更はありません」と表示)。別のファイルへの名前を付けて保存と文字コードの変更 (`file.set_encoding`) では書き込む。名前を付けて保存で今の文書と同じファイルを指したときは上書き保存と同じ扱い (未編集なら書かない)。操作ごとの一覧は 03 §9.3 の「手順 0 の適用対象」。
- **外部変更チェック** の `metadata` もジョブで行う。v0.1 は保存直前の照合のみ。フォーカス復帰時の確認は v0.2、ファイル監視通知時は v0.5。明示の再読込 (`file.reload`、v0.1) は `Open` ジョブ (`OpenOptions.forced_encoding` に今の文字コード) で読み直し、`Complete` を `Origin::Reload` の Transaction として適用する (03 §9.5)。
- **閉じる**: 実行中の保存ジョブは完了を待ち、それ以外 (読込・検索等) はキャンセルする (03 §9)。
- **ジョブはユーザーの確認を待ってブロックしない**: `io` ワーカーは 1 本なので、確認待ちでブロックすると他の文書の保存も止まる。確認が要る場合 (区分 B・巨大ファイル・バイナリ等) はジョブを「確認が必要」という結果で一度終了し、回答の後に新しいジョブとして再投入する。回答で決まった状態 (済ませた確認・付ける読み取り専用の理由) は再投入する要求 (`OpenOptions`、保存は `SaveOptions` / `SaveMethodRequest`) に持たせる (再投入で JobId が変わるので、JobId には紐づけない)。

### 9.4 async 境界

- core は `async fn` を公開しない・使わない。`Future` も扱わない。
- tokio ランタイムは eve-lsp / eve-ai の内部に閉じ、core とは「リクエストメッセージ (Snapshot 付き)」と「`HostMsg::Service` 応答」だけでやり取りする。
- AI のストリーミング応答は小さな断片メッセージとして届き、core は Proposal/チャットを逐次更新する。キャンセルは core → サービスへのキャンセルメッセージ。
- これにより v0.x のバイナリは tokio を含まない (起動時間・サイズ。cargo feature で分離)。駆動 API (§10.5) も stdio の同期読み書きで実装し、tokio を使わない。

### 9.5 起動シーケンス (NFR-101 対応)

順序の要点: **設定読込 (`Host::new`) → `Frontend::init(&FrontendConfig)` (端末初期化と Capabilities の判定) → `Editor::new(ports, config, caps)` → `start_input` → `Editor::open_initial` → 最初の Frame** (`Frontend::init` 以降は `Host::start`)。bin は `Host::new(args)?.run(&mut frontend)` を呼ぶだけで (`Host::new` は `HostBuilder` の既定の組み立て、§9.2)、`run` は `start` の後にループに入る。外部のループで駆動する場合は `start` を呼んでからそのループで `step` を呼ぶ (§9.2)。

1. 引数解析 (軽量パーサ)。`--version` / `--help` はここで終了。
2. 設定読込 (**メインスレッドで同期**。ADR-0020 の例外。数 KB の TOML、予算 ≤ 2 ms (p50。テーマの段の解決と同梱の言語ファイルの読込を含む。07 §3.2、09 BM-101a の内訳と同じ。v0.4 のユーザーの言語ファイル (07 §17.4) も、選んだ言語のものだけをここで読み、同梱の文言に重ねる。全訳のファイルでの増分は 3 ms 以下が目安 (参考値。M26 の (2) で 1 ms から改めた。下の計測と 07 §17.4)。最悪の場合 (上限の 1 MiB のファイルで、診断が 1 ファイルの上限の 100 件と「ほか N 件」に達する) でも、読込・検査・重ね合わせは 20 ms 以内を目安とし (参考値。BM-101a の参考の行で測る)、起動は止めない。M26 の (1) の計測 (開発機の release ビルドで、ヒープの使用量の山を数えた参考値): 書ける構造の上限 (07 §17.4。インラインの表・配列を書けず、キーは 8 段まで、キーの段の総数は 2 万まで) の近くまで表とキーを並べた 1 MiB のファイルで約 20 ms・約 27 MiB、上限を超えて構文を読む前に拒むファイル (配列・インラインの表・深いキー・2 万を超えるキーの段) は 1 ms 未満・0.1 MiB、全訳のファイル (約 60 KB) は約 3 ms・約 1 MiB。M26 の (2) で、よくある文字 (ASCII・かな・CJK 統合漢字) の表を引かない近道を検査に足して約 2.2 ms (検査が約 0.8 ms、位置付きの構文の木が約 0.3 ms、重ね合わせが約 0.15 ms) になり、BM-101a の参考の行 (同じ回に交互に測った言語ファイルの無い起動との差の中央値、開発機で 100 回) は約 3.0 ms (言語ファイルの無い起動は約 3.1 ms) だった。目安を 3 ms に改めた。上限を置く前は、配列を並べた 1 MiB のファイルで約 113 MiB・110 ms、深い表を並べたファイルで約 310 MiB・240 ms だった。ファイルの一覧・開き方・上限は 07 §17.4)、正規表現は遅延コンパイル。エラーは保留して後で表示)。テーマ解決で 4 段の Style 表を作る (色の数はたかだか数十)。保留した診断は `Editor::new` の直後に `Editor::report(HostReport::ConfigDiagnostics(..))` で core に渡し、core が最初の Frame の後に示す (§5.4、07 §4.3)。
   - **大きすぎる設定と遅い設定ディレクトリへの備え** (提案、OQ-190): (a) `config.toml` が **1 MiB** を超えたら読まずに (内容を解析せず) 診断を 1 件出し、ユーザー層を欠いた状態 (既定値) で起動する (数 KB を想定した 2 ms の予算と NFR-101 を守る。TOML 構文エラーと同じ「そのファイルを無視」の扱い、07 §3.3)。(b) 設定の読込を `io` ワーカーのジョブで行い、メインは最大 **200 ms** だけ待つ。間に合わなければ既定値で起動を続け、届いた時点で反映する (ネットワーク上のホーム・`EVE_CONFIG_DIR` で読込が止まっても起動が止まらない)。後から反映するときは、`FrontendConfig` に載る項目 (`Frontend::init` に渡し済み) だけは次の起動から効くことを診断で示す。(b) を採るなら §4.4 規則 4 の例外 (メインスレッドでの同期の読込) は不要になる。
3. ログの準備 (購読者の登録だけ。**ファイルを開く・state_dir を作るのは最初の warn 以上のイベントまで遅延**。既定レベル warn。`EVE_LOG` は単純なレベル名のみ受理)。
4. `Frontend::init(&FrontendConfig)` で端末初期化 (raw モード、代替スクリーン、ブラケットペースト (Unix のみ。Windows は送らない)。拡張キーボードプロトコル (kitty keyboard protocol) の有効化は v0.2 で入れ、そのときも **問い合わせず無条件に push** する。v0.1 は push しない (ADR-0039、01 FR-606))。端末への能力問い合わせは起動経路で行わない (応答待ちが NFR-101 を圧迫し、応答の解析が入力ストリームと混ざるため。起動の後も問い合わせない、OQ-61 (確定 (推奨案、2026-11-20)))。能力は受信したイベントの形式から後で判明し `CapabilitiesChanged` で core に伝える。色深度は `theme.color_mode` と環境変数だけで判定する (04 §5)。`init` が返した Capabilities で `Editor::new` を呼ぶ。`init` の直後に `Frontend::emergency_restore_info()` を取得して保持する (受信スレッドが使う、§9.6)。Unix では、同じ値で異常終了のシグナル (SIGSEGV など) のハンドラ `term::install_crash_restore` も付ける (端末の復元だけを行う、05 §11.1)。
   - **任意の端末機能の有効化の失敗は起動エラーにしない**: ブラケットペーストの有効化 (`?2004h`) や拡張キーボードプロトコルの push が `Unsupported` 等のエラーを返したら、無視して起動を続け、`Capabilities` の該当項目 (`bracketed_paste` / `enhanced_keys`) を false にして知らせる。起動エラーにするのは raw モード・代替スクリーン等の必須の初期化の失敗だけ (04 §14.1)。kitty keyboard protocol の push は Unix だけで行い、Windows では行わない。Windows はブラケットペースト (`?2004h`) を送らない (入力は自前の `ReadConsoleInputW` ループで、貼り付けは個別のキーとして届くのでバースト検出で合成する、04 §6.6。`Capabilities.bracketed_paste` は false)。
5. 入力スレッドと `io` ワーカーの起動 (`bg` とログスレッドは遅延)。Windows ではセッション終了通知のスレッドも起動する (v0.2。隠しウィンドウの作成はそのスレッドで行い、メインスレッドは待たない。§11.2.1。コストは 09 BM-101a で計測)。クリップボードはここでは初期化しない (§6.3)。
6. 端末サイズ取得 → `Resize` を core に送る → `Editor::open_initial_files(files, read_only, forced)` (ファイル読込ジョブ投入。v0.5 の M33 から、その前に言語定義の読込 `ReadLanguages` (07 §9.6 の LANG-2) を `io` に積む。`io` は直列なので、起動時の文書は定義が届いた後に開き終わる) → **空/読込中の最初の Frame を即描画**。
   - **標準入力 (`evoeditor -`、v0.4 の M25)**: 標準入力が端末でないとき、Host は手順 4 の前に `StdinSource` を作って `eve-stdin` を始め、**OQ-219 の 9** により最初のデータか EOF (または上限・読取の失敗) が届くまで手順 4 (端末の初期化) を遅らせる (待つ間は stderr に `stderr.stdin.waiting` の 1 組。03 §9.2.2 の「端末の初期化の時期」)。この待ちは NFR-101 の起動の区間に含めない。読み終えたら端末のモードを入れ直して全面を描き直す (SIGCONT の再初期化と同じ経路、05 §11.1)。**実装 (M25 の (9))**: bin が `PlatformStdin` を作って `JobPorts.stdin` に入れ (Host の組み立て)、`PlatformStdin::wait_ready` で最初の知らせを待ってから (100 ms の間に届かなければ `stderr.stdin.waiting`)、終了の要求の受信を入れて `Host::run` (手順 4) に進む。待った後にメインの `Arc` を手放し、`ThreadJobSpawner` は標準入力を `io` / `bg` に渡さず `OpenStdin` の投入で `eve-stdin-job` へ移す (`Arc` を最後に手放すのを `eve-stdin-job` にする)。読み終えた (`StdinDone`) ら Host が `Frontend::reinit_terminal` を呼ぶ
7. 以降、遅延初期化: 検索ワーカー・ログファイル・クリップボード・(v0.6) シンタックス文法・ファイル監視・(v1.L) LSP/AI は必要時に起動。

予算の目安 (プロセス内、p50): 引数解析 0.05 ms → 設定読込 ≤ 2 ms → 端末初期化 ≤ 1 ms (Windows ≤ 2 ms) → スレッド起動 ≤ 0.3 ms → 最初の Frame の生成と書込 ≤ 1 ms。合計は Windows で ≈ 5.4 ms で、NFR-101 (a) の判定値 8 ms に対して約 1.5 倍の余裕。

### 9.6 終了・シグナル

| 契機 | 対話 | 手順 |
|---|---|---|
| ユーザー操作 (`app.quit`、`Ctrl+Q`) | **あり** (未保存確認、FR-107) | 確認 → 実行中の保存ジョブと退避先への書込の完了を待つ (03 §9.7 の「退避先に書く間の終了」)。**5 秒** を超えても終わらなければ `ui.confirm.quit_saving` (`[W] 待つ` ★ / `[Q] 保存を中止して終了`。`Esc` は「待つ」。04 §15.2、05 §11.5) を出す。「保存を中止して終了」は実行中の保存ジョブに cancel を送り (ジョブの段は見ない。置換・上書きを始めたジョブは取消しを無視して完了する、§4.5 の「取消し」)、ジョブの終端の結果を最大 2 秒待ち (置換中なら終わるまで。03 §9.7.1 の (c))、**dirty な文書 (と、まだ名前を付けて保存していない標準入力の文書。v0.5 の M29、03 §10.1 の「対象」) を退避してから** (§11.2.1 の書き手と形式。`reason = "quit_aborted_save"`。core は `Effect::Quit { rescue: QuitRescue::DirtyDocuments, stderr, .. }` で Host に求める、§6.3) 進む → `Frontend::restore` → **置換中フラグが下りるまで待つ** (タイムアウトなし。下記) → stderr の行 (`Effect::Quit.stderr` と、退避したときの `stderr.recovery.*`) を出す → 終了 |
| Windows のコンソールクローズ・外部からの CTRL_C / CTRL_BREAK (v0.1)、ログオフ・シャットダウン (v0.2、ベストエフォート)、SIGTERM / SIGHUP / 外部からの SIGINT / SSH 切断 (macOS / Linux を出荷する版) | **なし** (送信者は停止を期待しており、対話は届かない) | 下記の役割分担 |
| SIGTSTP (Unix) | なし | 端末復元 → 停止 → SIGCONT で再初期化・全再描画 (04 §14.5)。サスペンドのコマンドは v0.2 |

**非対話終了の役割分担** (ADR-0023): メインスレッドが端末への書込でブロックしていても (SSH の停止、ConPTY の詰まり) 退避できるよう、メインに依存しない。

順序は 1 つに決め、段ごとの時間と合計の上限は [§11.2.1 の「終了の順序と時間予算」](#1121-緊急退避の方式-正本adr-0023) の表を正本とする。

1. **退避**: シグナル・コンソールハンドラ (またはセッション終了通知) のスレッドが **直ちに `EmergencySnapshot` から退避を書く** (§11.2.1)。メインを待たない。退避はプロセスで 1 回だけで、既に他の経路が書いていれば、その完了 (または時間予算の満了) を待つ (§11.2.1 の「1 回だけ」の規則)。
2. **メインへの通知と終了待ち**: `HostMsg::Signal` を送り、**最大 2 秒** メインが終了するのを待つ。メインは `Signal` を受けたら、退避の完了 (`Done`) を待つ → `Frontend::restore` → 置換中フラグが下りるのを待つ → 終了する (通常終了と同じ「restore → フラグ待ち」の順)。**`CTRL_CLOSE_EVENT` とセッション終了では送るだけで待たない** (端末はコンソールごと閉じられるので復元は要らず、OS の猶予の中で 3 を済ませて戻るため)。**セッション終了は 3 の後に送る** (05 §11.2 の M9d。`WM_ENDSESSION` から戻った後は OS がいつ終わらせてもよく、端末もセッションごと消えるので、早く送っても得るものが無い。S-11 の実機確認はこの順で通った)。
3. **置換中フラグの待ち**: メインが終わらなかったとき (CTRL_CLOSE では 2 の直後に、セッション終了では 1 の直後に)、受信スレッドが **置換中フラグ** が下りるのを待つ (合計上限の残りの範囲)。置換中フラグは **計数** (`ReplacingCount`。eve-core の型で中身は `Arc<AtomicUsize>`。Host が起動時に作って FileSystem の実装と受信スレッドに配る、§4.4) で、保存ジョブ (FileSystem の実装の中) が RAII ガード `ReplacingGuard` (作るときに 1 増やし、drop で 1 減らす) で上げ、0 のとき「下りている」とする。上がっているのは **利用者のファイルの置換 (`ReplaceFileW` / rename) と、直接上書きの書込 (05 §4.4 手順 6〜7、書込の全体) の間** だけである (置換の途中でプロセスが終わると Windows では元ファイルが退避名に移ったままになり、直接上書きの途中では元ファイルが半端に書き換わるため)。状態ファイルの書込 (`SaveOptions.state_file = true`: スワップ・「退避先に保存」) と緊急退避の manifest の更新は上げない。置換の前 (一時ファイルの書込中) と直接上書きの事前バックアップ中の保存ジョブは待たない (一時ファイル・一時名のバックアップが残るだけで元ファイルは無傷)。
4. **端末の緊急復元** (CTRL_CLOSE とセッション終了では行わず、ハンドラから戻る): 受信スレッドが eve-platform の Host 部品 `emergency_restore(handle, bytes, saved_mode, restored)` を、Host が `Frontend::init` の直後に `Frontend::emergency_restore_info()` で取得して保持していた値で 1 回だけ呼び、`128+n` で終了する。復元はメインの `restore()` と「復元済み」の原子フラグ (`EmergencyRestoreInfo.restored` の `TermRestoredFlag`。frontend が作り、Host が受信スレッドに配る、§9.2) を共有し、CAS で立てた側だけが行う。**Windows (v0.1)**: コンソールには非ブロッキングの書込が無いので、std の `stdout()` のロックを通さず、描画先の生ハンドル (コンソールの出力ハンドル、またはリダイレクト時の `CONOUT$`) に、コンソールなら `WriteConsoleW`、そうでなければ `WriteFile` で直接書く。内容は先頭の **CAN (0x18)** (書きかけの VT シーケンスを打ち切る) + 復元の固定のバイト列で、最後に `SetConsoleMode` を保存値に戻す。書込は `emergency_restore` の中の使い捨てのスレッドで行い (コンソールの選択モード中などは書込が止まるため。§9.1)、受信スレッドは最大 200 ms だけ待って先へ進む (正本は 05 §11.2、固定のバイト列は 04 §14.3)。**Unix (macOS / Linux を出荷する版)**: 非ブロッキング書込で 1 回だけ試す (05 §11.4)。

外部からの CTRL_C / CTRL_BREAK は 1〜4 の手順。`CTRL_CLOSE_EVENT` はハンドラから戻るとプロセスが終了させられる (約 5 秒の猶予) ので、1・2 (送るだけ)・3 を受信から 4.5 秒の中で行って戻る (3 の待ちは t = 4.3 s で打ち切る。§11.2.1 の表)。ログオフ・シャットダウンは対話的なアプリにはコンソールイベントとして届かず、セッション終了通知 (隠しウィンドウ) で受ける **ベストエフォート** の扱い (v0.2、§11.2.1。手順は 1・3 と送信で、送るのは 3 の後。CTRL_CLOSE とは送る位置だけが違う)。手順の時系列の詳細は 05 §11。

- **保存中の終了**: 終了の要求の時点で保存ジョブか退避先への書込 (`WriteRecovery`) が実行中なら、5 秒待ってから `ui.confirm.quit_saving` を出す (04 / 05 / 07 と同じ方式。既定と `Esc` は「待つ」)。「保存を中止して終了」を選ぶと、実行中の保存に cancel を送り (main はジョブの段を見ない)、ジョブの終端の結果を待つ (退避先への書込は取り消さず、終端も待たない。それより後に投入した保存も待たない。03 §9.7 の「退避先に書く間の終了」)。置換の前の段のジョブは `Failed { Cancelled }` (`info.save.aborted`、§9.3) で終わり、置換・上書きを始めたジョブは取消しを無視して完了する (§4.5 の「取消し」)。その後 dirty な文書を退避してから終了する (未保存の内容は退避先に残る。終了時のメッセージで退避先を示す)。
- **通常終了と置換中フラグ**: ユーザー操作の終了 (`app.quit`) と `Effect::Quit` は、`Frontend::restore` の後、置換中フラグが下りるまで `exit` しない (原子的置換は通常数 ms で終わり、直接上書きは書込を途中で止めると元ファイルが壊れるので、時間予算を設けない。§11.2.1 の表)。**待つ前に知らせる**: 端末を復元した後は画面に何も出ないので、フラグが上がっていたら Host は待ち始める前に stderr へ 1 行 `stderr.quit.waiting_save` (「保存の完了を待っています: {path}」) を出す (待たずに済むときは出さない)。`{path}` は Host の `JobSpawner` が覚えている実行中の `Save` ジョブの保存先 (投入時に記録し、終端の結果を受信口で受けたら消す) を、core と同じ表示用パスの変換 (§4.4) で文字列にしたもの。複数あれば保存先ごとに 1 行ずつ出す。この行は終了の順序 (§11.2.1 の表) の段 3 の前に出る行で、段 5 の行 (`Effect::Quit.stderr` と `stderr.recovery.*`) より前に出る。

- **標準入力のスレッド (v0.4 の M25)**: どの終了の経路でも、`eve-stdin` と `eve-stdin-job` (§9.1) の終わりを **待たない** (読みかけのパイプで終了が止まらない)。止める合図 (05 §9.1 / §9.2) を送るだけで、`exit` で終わらせる。`JobSpawner` の drop がレーンの終わりを待つ実装 (`JOIN_WAIT`) でも、このレーンは待たない。
- **終了コード表の正本は [07 §18.4](07-config-extensibility.md#184-終了コード)** (OQ-28 で確定) とし、本書は値を再掲しない。05 は OS 差のみを書く。
- OS ごとのシグナル・コンソールイベントの受け方は 05-platform。

## 10. 拡張点 (Extension Points) とプラグイン方針

### 10.1 MVP 時点で用意する拡張点 (内部 API)

外部プラグインは作らない (NG9) が、以下は **最初から登録 API・型として設計** し、組込み機能自身がそれを使う。ただし trait は **最初の利用者と同時に定義** し (ADR-0028)、v0.1 では型・ID・列挙を残す (予約する) ものと実装するものを分ける。最初の利用者が v0.1 にいないものは予約に留める ([ADR-0039](10-decisions.md#adr-0039-v01-の範囲の整合と先行投資の縮小))。

| 拡張点 | 形 | v0.1 の扱い | 最初の利用者 | 将来の利用者 |
|---|---|---|---|---|
| Command 登録 | `CommandRegistry::register(CommandSpec)` (実行時登録可能) | **実装** | 全組込みコマンド | プラグイン、AI ツール、駆動 API |
| 権限判定フック (X20) | `execute` が `(source, permission)` を照合 | **実装** (v0.1 の主体は User のみ) | 全組込みコマンド | 駆動 API (External)、AI、プラグイン |
| `InvocationSource::External` / `Origin::External` (X16) | enum 変種 | **予約** (変種のみ) | 駆動 API (v0.2 以降) | MCP サーバ (v1.L-b 候補) |
| `EditorEvent` (X17) | eve-view の列挙 (serde 可) と `Editor::drain_events()`: 変種は下の `EditorEvent` (v0.1 で発火するのは `DocumentOpened` / `DocumentChanged` / `DocumentSaved` / `DocumentClosed` / `MessageShown` / `OverlayChanged`。他は変種の予約)。編集範囲の要約 `edits: Option<EditSummary>` は v1.L で追加する (下記) | **実装** (Document 系 + Message + Overlay のみ発火)。`EditSummary` は **型の予約のみ** | EmergencySnapshot の更新、シナリオの検査 | swap (v0.2)、syntax、lsp (増分同期)、ai (ローカル LLM のキャッシュ境界の判定・補完の破棄、06 §6.7)、プラグイン |
| 読み取り専用 `Query` API (X18) | `Editor::query(Query) -> Result<Answer, QueryError>` (型は下記): 文書一覧・文書テキスト範囲・選択・ステータス項目・オーバーレイモデル・能力・コマンド一覧 (when 評価済み)・キーマップ逆引き。すべて Snapshot / Frame 由来の不変データで副作用なし | **実装** (文書一覧・Window 一覧・テキスト範囲・選択・ステータス・オーバーレイ・能力。01 NFR-707 AC-4)。コマンド一覧とキーマップ逆引きは **変種名の予約のみ** | テストの assert (シナリオ) | 駆動 API、MCP サーバの read 系ツール、AI の ContextBuilder (除外・予算の適用点を 1 箇所にする) |
| キーマップ層 | 層の追加/優先度 | 既定層のみ (ユーザー層は v0.2) | 既定 | ユーザー、Vim モード、プラグイン |
| Decoration Provider | `fn decorations(doc, visible_range) -> Iterator<Decoration>` + 優先度 | **trait は定義しない** (v0.1 は選択と検索一致のスタイルを Frame 生成で直接合成) | v0.6 でも trait にしない (構文の色も、行モデルの生成で直接合成する。docs/review/v0.6-plan.md の A-D13)。外から Decoration を足す利用者 (v1.L の診断・AI 差分) の着手時に見直す | 診断、AI 差分 |
| 仮想テキスト Provider | 行内/行間の仮想テキスト | 型だけ予約 | — | インレイヒント、AI ゴーストテキスト |
| `SyntaxProvider` trait | 解析・ハイライト (03 §16.3) | 定義しない | eve-syntax (v0.6) | — |
| `LanguageService` trait | 補完・診断・定義・ホバー・フォーマット (非同期結果) | 定義しない | eve-lsp (v1.L) | eve-ai (補完) |
| パネル/オーバーレイモデル | 意味的 UI モデル (List / Tree / Chat / Diff) | List / Prompt / Confirm を実装 (Help は v0.2) | パレット、確認。ファイルツリー (v0.6 の M41。パネルの Tree、§8.2.1) | AI チャット、差分承認 |
| Ports | §4.4 | 4 つを実装 | eve-platform | テスト、サンドボックス化 |
| `Frontend` / `Host::step` (X21) | §9.2 (外部のループ向けの `wait_hint` / `set_waker`、送信口の `InputSink`、部品の差し替えの `HostBuilder` を含む) | **実装** | eve-tui、eve-testkit の `HeadlessFrontend` (ヘッドレス参照レンダラ) | 他アプリへの組込み (アプリが `Frontend` を実装して自分のウィジェットに描く) |
| `#[non_exhaustive]` + `CONTRACT_VERSION` (X22) | §8.4 | **実装** | — | — |
| cargo feature 境界 (X23) | `eve-encoding` の `legacy`、bin の `headless` | **枠だけ (headless の中身は v0.2)** | — | 組込み用途での依存削減 |
| シナリオ DSL (X24) | 書式を公開形式扱い (正本は 11-dev-workflow) | **v0.2** (v0.1 は Rust の Harness で書き、その API の語彙を DSL と同じにしておく) | テスト、AI エージェント | ヘッドレスのバッチ編集 (`--script`) |

**`DocumentChanged` の編集範囲の要約 (型は v0.1 で予約、生成は v1.L、OQ-136 / ADR-0039)**: v0.1 は下の型を eve-view に置くだけで、`DocumentChanged` には載せない。最初の利用者 (LSP の増分同期・ローカル LLM のキャッシュ境界) と同時に、`edits: Option<EditSummary>` として追加する (C2 / C3 で許される「追加」)。`edits` は、その Transaction の ChangeSet を旧 Revision 上の座標で要約したもの。購読者が「どこから先が変わったか」を文書全体を走査せずに知るために使う (LSP の増分同期、ローカル LLM のプロンプトキャッシュの境界の判定と補完の破棄 (06 §6.7)、MCP / 駆動 API の購読者、swap の差分判定)。ChangeSet は既に手元にあるので、要約のコストは編集箇所の数に比例するだけである。

```rust
// eve-view (#[non_exhaustive])
enum EditSummary {
    Exact(Vec<EditDelta>),          // 編集箇所が 64 以下 (旧 Revision 上で昇順・重なりなし)
    Coarse { first_old: usize, last_old_end: usize, len_delta: isize }, // 64 を超えたら範囲だけ
    Replaced,                       // 全置換 (Reload・復旧)
}
struct EditDelta { old: ByteRange /* 旧 Revision 上 */, new_len: usize }
```

- 本文 (挿入されたテキスト) は運ばない。必要な購読者は `Query` (X18) で新しい Revision から取り出す (除外・権限の適用点を `Query` の 1 箇所に保つ)。
- `origin_kind` は `Origin` の種別と `is_undo` フラグだけ (下の `OriginKind`。Undo / Redo は `Origin` の変種ではなく、元の Origin + `is_undo`。03 §6.3)。AI 由来の変更で自分の補完を破棄しない等の判定に使う。

**`EditorEvent` / `Query` / `Answer` の型 (正本)**: eve-view に置く (serde 可、`#[non_exhaustive]`)。変種の追加は §8.4 の手続き。v0.1 は「発火・応答する」変種と「名前だけ予約する」変種を分ける (ADR-0039)。

```rust
// eve-view
enum EditorEvent {
    // ── v0.1 で発火する ──
    DocumentOpened  { doc: DocumentId },                          // 読込が完了した (Complete / NewFile)、または無題の文書を作った
    DocumentChanged { doc: DocumentId, revision: Revision, origin_kind: OriginKind }, // Transaction を適用した (§5.2)。edits は v1.L で追加 (上記)
    DocumentSaved   { doc: DocumentId, revision: Revision /*保存した Snapshot の Revision (= JobRequest.base)*/, path: String /*保存先の表示用パス (05 §3.3)*/ },
    DocumentClosed  { doc: DocumentId },
    MessageShown    { level: MessageLevel /*Info | Warn | Error*/, key: String /*MessageKey の名前 (例 "info.save.done")。MessageKey の型は eve-core なので名前で運ぶ。文言は Frame の MessageModel*/ },
    OverlayChanged  { window: WindowId, overlay: Option<OverlayKind> /*List | Prompt | Confirm | Help | Diff。None は閉じた*/ },
    // ── 予約 (変種名のみ。最初の利用者の版で発火させる) ──
    SelectionChanged { view: ViewId },                            // LSP・AI (v1.L)
    FocusChanged     { window: WindowId, focus: FocusTarget },    // 駆動 API (v0.2 以降)
    JobProgress      { doc: DocumentId, bytes: u64, total: Option<u64> }, // 駆動 API
    CapabilitiesChanged(Capabilities),                            // 駆動 API
}
struct OriginKind { origin: OriginTag, is_undo: bool }
enum OriginTag { User, Command, Paste, Reload, Recovery, Ai, Plugin, External, Lsp, System } // Origin (03 §6.3) から中身を除いた種別。Origin に変種が足されたら同時に足す

enum Query {
    // ── v0.1 で応答する (01 NFR-707 AC-4 の検査に使う) ──
    Documents,                                     // 文書一覧 (各文書の ViewId を含む)
    Windows,                                       // Window の一覧 (WindowId と、その Window の ViewId・フォーカス)。テストと駆動 API が宛先の ID を得る手段
    DocumentText { doc: DocumentId, range: Option<ByteRange> /*None は全文*/ }, // 決定性は 03 §6.5 (同じ Revision・同じ範囲 → 同じバイト列)
    Selection { view: ViewId },
    Status { window: WindowId },
    Overlay { window: WindowId },
    Capabilities,
    // ── 予約 (変種名のみ。QueryError::Unsupported を返す) ──
    Commands { window: WindowId },                 // when 評価済みのコマンド一覧 (駆動 API・MCP)
    KeymapReverse { command: CommandId },          // キーマップ逆引き (ヘルプ・ヒント、v0.2)
}
enum Answer {
    Documents(Vec<DocumentInfo>),
    Windows(Vec<WindowInfo>),
    DocumentText { doc: DocumentId, revision: Revision, range: ByteRange, text: String /*改行は非正規化、不正バイトは PUA エスケープのまま*/ },
    Selection { view: ViewId, doc: DocumentId, revision: Revision, ranges: Vec<SelRange { anchor: u64, head: u64 } /*バイトオフセット*/>, primary: usize },
    Status(StatusModel),                           // Frame と同じ型 (§8.2)
    Overlay(Option<OverlayModel>),                 // 最前面のオーバーレイ (§8.2)。無ければ None
    Capabilities(Capabilities),
}
enum QueryError {
    UnknownDocument(DocumentId), UnknownView(ViewId), UnknownWindow(WindowId),
    NotLoaded(DocumentId),                         // load_state が Ready でない (DocumentText / Selection)
    RangeOutOfBounds { len: u64 },                 // range が文書の外、または UTF-8 の境界でない
    Unsupported,                                   // 予約の変種 (この版では応答しない)
}
struct DocumentInfo {
    doc: DocumentId,
    path: Option<String>,                          // 表示用 (05 §3.3)
    untitled_name: Option<String>,
    revision: Revision,
    dirty: bool,
    load_state: LoadStateView,                     // eve-view 用の列挙 (eve-core の load_state を写したもの)
    read_only: Vec<ReadOnlyReasonView>,            // 読み取り専用の理由を優先順に (空なら理由なし)。v0.3 で Vec<String> (変種名の文字列) から型に改めた (STR-C6)
    views: Vec<ViewId>,                            // この文書を表示している View (v0.1 は 1 つ)
}
enum LoadStateView { Loading, Partial /*v0.4 の M25。先行表示の間 (03 §9.2.1)。DocumentText / Selection は NotLoaded*/, Ready, Failed } // #[non_exhaustive]。Partial の追加は C2 の追加 (CONTRACT_VERSION は 0 のまま)
enum ReadOnlyReasonView {                          // eve-core の ReadOnlyReason (§5.1、03 §9.6) を 1 対 1 に写したもの。変換は eve-core
    FileAttribute, UserRequested, NoWritePermission, InvalidBytes, StatefulEncodingWithInvalidBytes,
    Binary, LargeFileViewer, LoadIncomplete,
}
struct WindowInfo { window: WindowId, views: Vec<ViewId> /*v0.5: 全ペインの表示中の View (レイアウトの木の葉の順、03 §9.9)*/, focus: FocusTarget /*§8.2*/ }
// DocumentInfo.views は、その文書の View 全部 (どのペインにも表示していない View、ペインに属さない View を含む。03 §9.9 の PANE-1)。今の実装と同じ意味で、
// eve-view の doc コメントの「表示している View」は FR-509 の PR で直す
struct ByteRange { start: u64, end: u64 }          // eve-view の位置の範囲 (バイトオフセット、ADR-0010)。eve-text の同名の型 (ByteOff (usize) の組、03 §19) とは別の型で、
                                                   // eve-view は他の eve-* に依存しないので別に持つ。所有と変換規則は §12.2
```

### 10.2 AI 連携のアーキテクチャ上の位置づけ ([ADR-0013](10-decisions.md#adr-0013-ai-連携の基本方針))

詳細は 06-ai-integration。ここでは境界のみ規定する。AI 連携は v1.L から。

```
            ┌────────────── eve-core ──────────────┐
User ─────▶ │ Command (ai.propose_edit 等)          │
            │   └─ ContextRequest を組み立て        │──(Snapshot + 範囲 + メタデータ)──▶ eve-ai
            │        ・Query で範囲を取り出し        │                                   ├ 伏字化 (秘密情報検出)
            │        ・除外パターン適用 (core 側)   │◀── 承認待ち ───────────────────────┤ 送信先ポリシー
            │        ・送信プレビュー/承認 UI       │                                   ├ Provider (OpenAI互換/Anthropic/ローカル)
            │ Proposal 受信 (Hunk@base_rev)         │◀── HostMsg::Service (stream) ──────┘
            │   └─ 差分オーバーレイで提示           │
            │   └─ 承認 → Transaction(Origin::Ai)  │  ← 文書変更はここだけ
            └───────────────────────────────────────┘
```

規約:

1. **AI は文書を直接変更できない。** 出力は常に `Proposal` (Hunk + base Revision + 説明) で、ユーザー承認後に core が Transaction として適用する。
2. **送信内容の決定権は core (ユーザー) 側**: どのファイル・範囲を送るかは core がポリシー (除外パターン・ワークスペース境界・承認設定) を適用して確定し、eve-ai は受け取ったものしか送らない。eve-ai はさらに秘密情報検出で二重に防御する。
3. **AI からのツール呼び出し** (v1.X) は CommandInvocation に変換され、CommandSpec の `permission` と承認ポリシーで許否が決まる (§10.4)。
4. **プロバイダは trait で抽象化** し、**ローカル LLM を一級市民** として扱う (ADR-0034)。クラウド API より先に、llama.cpp の `llama-server` のネイティブ API (能力の取得・トークン計数・プロンプトキャッシュ・FIM・文法制約) まで深く使い、OpenAI 互換のローカルサーバ (Ollama / LM Studio / vLLM / llamafile 等) は能力の範囲で使う。接続先は既定でループバック (定義の正本は 06 §11.3) のみで、LAN のホストは設定で明示した場合だけ (06 §11.3)。ネットワーク到達先は設定で明示されたエンドポイントのみ。能力モデル・プロンプト構築・要求の調停は eve-ai の内部に閉じ、core から見た AI は `AiService` (submit / cancel、結果は `HostMsg::Service`) のままにする (ADR-0035)。
5. 外部プロセス連携 (外部エージェント (ACP)・MCP) は §10.3 / §10.5 の JSON-RPC 基盤を共用する ([OQ-11](10-decisions.md#oq-11-mcp-対応の方針))。
6. AI 関連の設定 (`ai.enabled`・`ai.providers`・`ai.approval`) はワークスペース層では **信頼済みでも適用しない** (提案中、OQ-36 の (a))。
7. 「AI がエディタを操作する」経路 (駆動 API・MCP サーバ) と「エディタが AI を使う」経路 (本節) は別の軸であり、`Proposal` 型・権限モデル・JSON-RPC 配管・`Query` API を共有する。
8. **ローカル LLM サーバをエディタが起動する場合 (管理モード、v1.L-b、オプトイン)** は、起動コマンドをユーザー設定の絶対パスに限り、`ProcessRunner::spawn_long_lived` で起動し、ループバックの空きポートと起動ごとのランダムな API キーで待ち受けさせる。推論エンジンをエディタのプロセスにリンクしない (プロセス内推論はしない、ADR-0034)。

#### 10.2.1 Proposal モデル (正本)

**型と失効規則の正本を本節** とする。06 は生成・提示・承認のフロー、UI モデル、プロトコル、状態遷移の詳細を書き、03 は core が提供する演算 (`ChangeSet::map_range -> Mapped | Overlapped`、`rebase`、1 Undo 単位での適用) を書く。どちらも型を再定義しない。**型は `eve-view` に置く** (データのみ。駆動 API・MCP で運べるようにする。演算は eve-core) (ADR-0032 X19、確定)。v0.1 では生成されないが型は置く。

```rust
// eve-view
struct Proposal { id: ProposalId, request: AiRequestId /*AI 要求の ID (06 §4)。Origin::Ai { request, proposal } (03 §6.3) と同じ型*/, summary: String, items: Vec<ProposalItem> }
enum ProposalItem {
    Edit   { doc: DocumentId, base: Revision, hunks: Vec<Hunk> },   // v1.L
    Create { path, content }, Delete { path }, Rename { from, to },  // v1.X 予約 (エージェント連携)。承認・取消し手段は 06 (OQ-85)
}
// v1.X 予約: 未オープン文書への編集は Edit の base を EditBase::{Open{doc, base: Revision}, OnDisk{path, content_hash}} に広げて表す (06 §7.1)。形は v1.X 着手時に確定
struct Hunk {
    id: HunkId,
    range: ByteRange,          // base Revision 上の置換範囲 (挿入は空範囲)
    replacement: String,
    note: Option<String>,
    state: HunkState,          // Pending | Accepted | Rejected | Stale | Applied
    flags: HunkFlags,          // TouchesRedacted (伏字復元を含む → 常に個別承認)、LargeDeletion 等
}
```

| 規則 | 内容 |
|---|---|
| 差分計算 | AI 応答 (全文・差分形式) から Hunk 列への変換は **eve-ai** が行う (core に diff 依存を入れない)。core は Hunk を受け取るだけ |
| 写像 (rebase) | base 以降の文書変更 (§5.3 の pending_changes、v1.L で導入) で **ハンク単位** に `map_range` する。結果が `Overlapped` のハンクは `Stale` (失効)。**ユーザー編集が範囲に重なる場合に加え、範囲の端に接する挿入も重なりとみなして失効** させる (誤適用より失効の方が安全、P1)。ほかのハンクは生き残る |
| 適用 | 承認済みハンクを **文書ごとに 1 つの Transaction** (`Origin::Ai{request, proposal}`、外部クライアント経由なら `Origin::External(client)`) にまとめて適用する (文書あたり 1 Undo 単位、FR-903)。複数文書にまたがる取り消し手段は OQ-84 |
| 適用後カーソル | 最初に適用したハンクの末尾 |
| 承認 UI | `OverlayModel::Diff` / `Confirm` (§8.2)。既定ボタンは拒否、表示直後の短時間入力無視 (04 §8.3、06) |
| インライン補完 | 全文が可視の仮想テキストを明示キー (Tab 等) で採用することは承認とみなす (00 G7 注記、06 §7.6) |

### 10.3 外部プラグイン機構 ([ADR-0014](10-decisions.md#adr-0014-拡張プラグイン機構の方針))

外部プラグインは v1.X。駆動 API (§10.5) は「エディタを外から **操作する**」API で、プラグインは「エディタに **機能を足す**」API であり目的が違う。プラグインのプロトコルは駆動 API の基本メソッドに登録系 (`contributes`) を足したものにし、型とフレーミングは駆動 API と同じ crate `eve-protocol` に置く (プラグイン専用のプロトコル crate は作らない、§4.1)。

**方式 (未決、ADR-0014 は提案中)**: 外部プロセス + JSON-RPC (stdio) を第一候補とする (言語非依存、クラッシュ隔離、LSP/AI/MCP/駆動 API と基盤を共用)。WASM は v1.X で再評価する。コンパイル時プラグイン (feature/crate) は組込み機能の構成方法としてのみ使う。自動化はシナリオ DSL と駆動 API で満たす。

### 10.4 権限モデル (AI・プラグイン共通、骨子)

| レベル | 内容 | 既定 |
|---|---|---|
| `read.visible` | 開いている文書の承認済み範囲を読む | AI: 都度/セッション承認 |
| `read.workspace` | ワークスペース内ファイルを読む (除外パターン適用) | 承認必須 |
| `edit.propose` | Proposal を出す (適用はユーザー承認) | 許可 |
| `edit.apply` | 承認なしで適用 | 禁止 (将来も明示 opt-in のみ) |
| `ui` | 通知・パネル表示 | 許可 |
| `exec` | 外部プロセス実行 | 禁止 (都度承認でのみ) |
| `net` | ネットワーク | 設定で明示されたエンドポイントのみ |
| `read.excluded` / `read.outside` / `fs.mutate` | 除外ファイル・ワークスペース外の読取、ファイル作成/削除/改名 (06 §8.2) | 承認必須 (v1.X) |

- **主体**: User (全権)、External (駆動 API・MCP の外部クライアント。既定は `read.visible` (承認不要。除外は適用) + `edit.propose` + `ui`。`exec` / `net` / `edit.apply` はどのモードでも常に拒否。保存は駆動モードの `--allow-write` 明示時だけで、それ以外は不可 (06 §8.2)。駆動モードと sidecar での既定の細目は [OQ-165](10-decisions.md#28-oq-161-以降-仕上げ段階の追加起票) で提案中)、Ai (v1.L)、Plugin (v1.X)。判定は §6.1 のフック。
- **強制可能性は方式に依存する**: eve-ai (本体内) の `net` は core/eve-ai が強制できる。外部プロセス型プラグインは OS 権限で任意のコードを実行できるため、`fs.*` / `net` は **作者の自己申告として表示するだけで承認対象にしない**。インストール時の承認は「このプラグインはあなたの権限で任意のコードを実行できます」の 1 点に集約する (提案、OQ-43)。「権限」という語は host API 経由で強制できるもの (`read.*` / `edit.*` / `ui` / `exec`) に限る。

詳細と UI は 06 (AI) / 07 (プラグイン) で定義する。

### 10.5 駆動 API (Stage D)

テストハーネス・スクリプト・AI エージェントが **同じ入口からエディタを操作する** ためのプロセス外 API (ADR-0032、確定。実装は v0.2 以降)。eve-testkit のハーネスと同じものをプロセス外に出したもので、JSON-RPC 基盤の最初の利用者になる。

| 項目 | 規定 (案) |
|---|---|
| 起動 | `evoeditor --headless --rpc stdio [--fake-ports] [--allow-write]`。**実装は v0.2 以降** (S-21 は v0.2 の M6 の後、ADR-0039。v0.1 はメソッド名と Frame JSON の形を予約し、プロセス内のシナリオハーネスで検証する)。v0.x は dev feature `headless` のみの **隠しオプション** (ヘルプに出さない。配布物に含めない、OQ-120)。**配布ビルド (v0.1 から) は `--headless` / `--rpc` / `--fake-ports` / `--allow-write` を予約名として受け付け**、「このビルドでは未対応です (v0.2 以降の開発版機能)」を出して **終了コード 2** で終わる (ファイル名の位置引数とは解釈しない。ファイル名は `--` の後。確定 (ユーザー回答)、07 §18.3) |
| トランスポート | stdio (`Content-Length` フレーミング、LSP と同じ)。動作中の TUI に接続する sidecar モード (v1.L-b 候補) は Unix ドメインソケット / Windows 名前付きパイプ (`runtime_dir`、所有者のみ、起動ごとのランダムトークン。名前付きパイプは所有者のみの DACL と `FILE_FLAG_FIRST_PIPE_INSTANCE` で作り、同名のパイプを先に作る乗っ取りを防ぐ。接続ごとに利用者が承認する、OQ-11)。**ネットワークは提供しない** |
| 駆動モード | プロセスは `Editor` を 1 つ持ち、クライアントが frontend の役を担う (入力を送り Frame を受ける)。`--fake-ports` で `MemFs` / `ManualClock` / `ManualJobSpawner` を使い **決定的** に動く (テスト・AI の検証ループ用)。`--fake-ports` は `HostBuilder` (§9.2) で部品を差し替えて作り、`Paths` を起動ごとの一時ディレクトリに固定し、緊急退避の書き手・クリップボード・ログの出力先も偽物にする (実際の `state_dir` やシステムクリップボードに何も残さない。§9.2 の部品の表) |
| メソッド (案) | `initialize{contract_version, client}` / `editor/input{window, event}` / `editor/execute{invocation}` / `editor/query{query}` / `editor/frame{window, format: json \| ascii}` / 通知 `editor/events` (`EditorEvent`) / 通知 `editor/effects` (クライアントが `ClipboardContent` 等で応答。`ClipboardText::Handle` は Host が文字列化して `Inline` で送る、§6.3) / 駆動モード限定: `host/tick{advance_ms}`、`host/runJobs`、`host/fs/{read,write,list}` (MemFs の読み書き・列挙。`--fake-ports` 時のみ。シナリオ無しで初期状態を作れる) / `shutdown` |
| 命名規則 | 07 §13.2 のプラグインメソッド (`document/*`、`edit/propose`、`ui/*`) と同じ系統にする (後でプラグインが駆動 API のメソッドを権限付きで使えるように) |
| 権限 | 駆動モードの主体は External。`exec` / `net` / `edit.apply` は常に拒否、保存は `--allow-write` 明示時のみ (`--headless` は対話的な承認 UI を持たないため)。sidecar は §10.4 の External 既定 (read + propose + ui) |
| 決定性 | 時刻・ID はクライアントが与えるか `host/tick` 由来。Frame JSON は `CONTRACT_VERSION` を含み、時刻・絶対パスを含めない (相対化) |
| ASCII Frame | `format: ascii` は編集面・クローム・オーバーレイを文字で描いたもの (LLM 向けのスクリーンショット)。`xtask scenario run --print-frame` と同じ出力 |
| MCP / ACP との関係 | **MCP サーバ** = sidecar モードの上の薄い写像 (`read_document` → `editor/query`、`propose_edit` → `edit/propose`。v1.L-b の候補)。MCP の型・語彙は写像の層の中だけで扱い、**駆動 API の契約 (メソッド・Frame JSON・`CONTRACT_VERSION`) に入れない** (MCP の仕様の変更を薄い層に閉じ込める)。**ACP クライアント** (v1.X) は方向が逆 (エディタがエージェントを駆動) で本 API とは独立。JSON-RPC の配管だけ共用。MCP クライアントは Could (確定 (ユーザー回答)、[OQ-11](10-decisions.md#oq-11-mcp-対応の方針)) |

## 11. エラー処理・パニック・ログ

### 11.1 エラー処理方針 ([ADR-0012](10-decisions.md#adr-0012-エラー処理とログ))

| 層 | 方針 |
|---|---|
| ライブラリ crate (text/encoding/view/config/core/platform/host/...) | `thiserror` による領域別の列挙型エラー (`IoError`, `EncodingError`, `ConfigError`, `CommandError` …)。`anyhow` は使わない |
| bin | `anyhow` で起動失敗等を集約し、人間向けメッセージで終了 |
| ユーザー向け | core はエラーを `Message { level, key: MessageKey, args, hint }` に変換して表示 (「何が起きたか」+「どうすればよいか」、NFR-602)。ダイアログで止めるのは保存失敗などデータに関わるものだけ |
| 回復可能性 | 外部要因 (ファイル・設定・ネットワーク・AI 応答・駆動 API の要求) のエラーは必ず回復可能として扱い、パニックしない (NFR-305) |
| 不変条件違反 | `debug_assert!` で検出。リリースでは可能な限り安全側に補正 + `error!` ログ |
| `unwrap`/`expect` | テスト以外では原則禁止 (clippy で検出)。不変条件が自明な箇所は `expect("理由")` |

### 11.2 パニック時の扱い (NFR-302)

- `panic = "unwind"` を維持する (abort にしない)。
- パニックフック (`std::panic::set_hook`) は **端末に触れない** (どのスレッドでも)。`run_job` (と Host の作業) を実行中のワーカー (スレッドローカルの印 `IN_JOB` が立っている) では **ログだけを書き、`HostMsg::Fatal` を送らない** (ワーカーがジョブ単位の `catch_unwind` で `Failed { Panic }` に変えて続けるため、§9.1)。メイン以外で `IN_JOB` が立っていないスレッド (入力スレッド等) ではメインへ `HostMsg::Fatal` を送るだけで、緊急退避は書かず、**退避と端末の復元はメイン (Host) が行う** (§9.1)。パニックフックはどのスレッドでも退避を書かず、§11.2.1 の「1 回だけ」の CAS に参加しない (メインのパニックは下の `catch_unwind` の後に Host が退避する)。
- メインループの各メッセージ処理を `catch_unwind` で包む。パニック時は (Host が): (1) 緊急退避、(2) 端末を復元し、置換中フラグを待つ (時間予算は §11.2.1 の「終了の順序と時間予算」のパニック・`Fatal` の列)、(3) クラッシュログ (バックトレース・バージョン・OS、**本文なし**) を保存、(4) 復旧方法をメッセージ出力して終了 (終了コード 70、OQ-28)。
- パニック後に処理を継続しない。非メインスレッドのパニックは §9.1。
- **パニックの記録に書く内容** (NFR-504。パニックフックの error のログ、クラッシュログ、stderr の `panic.*` の行のすべてに適用): 書くのは **場所** (`PanicHookInfo::location()` のファイル・行・列)、**スレッド名** (§9.1 のスレッドには名前を付けて作る)、**payload の型** (`&'static str` / `String` / その他) と、バックトレース (関数名とソースの位置だけで、値を含まない) に限る。payload の文字列を書くのは型が **`&'static str`** のときだけ (`panic!("固定の文言")` のように書式の引数を持たない、プログラムに埋め込まれた定数の文言)。**`String` の payload は書かない** (「String の payload (N バイト) は省略」とだけ書く): `format!` 相当で作られ、文書の本文・パス・設定値・エラーの `Debug` 表現を含み得るため (依存 crate のパニックの多くと、`Result::expect` (エラーの `Debug` を連結する) もこれに当たる)。`Option::expect("理由")` の payload も `String` になるので、記録に理由を残したい不変条件の違反は `panic!("理由")` (引数なし) で書く (§11.1 の `expect` の規則と併せて 09 のレビューのチェックリストで確かめる)。

#### 11.2.1 緊急退避の方式 (正本、ADR-0023)

**本節が緊急退避の方式 (公開物・書き手・形式・manifest のスキーマ・書く順・退避先) の正本** である (ADR-0023)。03 §10.1 は core 側の契約 (`EmergencySnapshot` に公開する内容と時期)、05 §11.4 / §7.5 は OS 別の書き手 (シグナル・コンソールハンドラ・隠しウィンドウ) と配置・命名・権限を書き、方式と manifest の項目を再定義しない。

シグナル・コンソールクローズ・ログオフは別スレッド (またはハンドラ) で届き、そのとき `EditorState` はメインスレッドが所有していて触れないため、別スレッドから読める公開物 (`EmergencySnapshot`) を用意し、受信スレッドがそれを直接書く。

| 項目 | 規定 |
|---|---|
| 公開 | `eve-host` は Editor の状態を変える呼出し (`open_initial` / `handle_input` / `on_job_result` / `tick` / `execute`) の **直後に毎回**、`Editor::take_snapshot_updates()` が返した文書 (Transaction の適用・保存の完了・読込の完了・閉じた文書) の **スロット** だけを `Editor::emergency_snapshot(doc)` の結果で更新する (§9.2 の `sync_emergency`)。`drain_events` には依存しない (`Host::step` が `Signal` / `Fatal` で抜ける前に処理したメッセージの分も公開済みになる) **スロット表は容量を固定せず、文書を開くときに伸ばす** (`ArcSwap<Arc<[Arc<ArcSwapOption<DocSnapshot>>]>>`、§14.1 MR12。arc-swap を使う。`DocSnapshot` の型は §5.4)。文書は開いたときに空きスロットを 1 つ割り当て (空きが無ければメインが表を 1 つ足して差し替える)、閉じたときに返す。文書の数に上限は設けず、全文書が緊急退避の対象になる。打鍵ごとの更新はその文書のスロットだけで、確保は `ArcSwapOption::store` に渡す小さな `Arc<DocSnapshot>` の 1 回だけ (本文の rope は clone で共有し、全文の複写はしない)。スロットを空にする条件は「文書が dirty でない (履歴の現在位置が保存点にある。まだ名前を付けて保存していない標準入力の文書は例外で、dirty でなくても空にしない。v0.5 の M29)」「読込中 (`Loading` / `Partial`。v0.4 の先行表示は `Loading` と同じく対象外)」「閉じた」の 3 つだけで判定する (03 §10.1・§5.4 の `emergency_snapshot` と同じ。保存中に入力した分は保存の完了の後も dirty なので消えない)。保存ジョブの実行中に閉じた文書のスロットは、その保存の完了まで空にしない (03 §9.2 の「閉じる手順」) |
| ロックの規則 | 退避の経路とパニックフック (ログの書込と `Fatal` の送信) では **ブロックするロックを取らない** (ArcSwap、または try_lock + 最大 50 ms の再試行)。パニックフックはパニックを起こしたスレッドで実行され、そのスレッドがロックを持っていればデッドロックするため。受信スレッドはメインやワーカーがロックを持ったまま止まっていても進めなければならないため |
| 書き手 | パニック (メインの `catch_unwind`。パニックフックは書かない: `IN_JOB` のワーカーではログだけ、それ以外のメイン以外のスレッドでは `HostMsg::Fatal` を送るだけで、退避はそれを受けたメインが書く、§11.2)、Windows コンソールイベント (`CTRL_CLOSE_EVENT` 等のハンドラスレッド)、入力スレッドの死亡など非メインスレッドのパニック (`HostMsg::Fatal` を受けたメイン)、Windows セッション終了通知 (下記、v0.2)、シグナル (Unix: signal-hook の専用スレッド。macOS / Linux を出荷する版) のいずれからも、公開済みの `EmergencySnapshot` だけを読んで書く。シグナル系は **メインを待たずに直ちに書く** (§9.6)。書込そのものは eve-platform の Host 部品 (安全な関数。`std::fs` を直接使い、Port を通さない。ディレクトリとファイルは所有者のみの DACL / 0700・0600 で作る) が行い、eve-host はそれを呼ぶ (R5)。Port を通さないのは、注入された Port の状態 (テスト用の偽物・ジョブのキュー) に左右されないため |
| スワップの書き手 (v0.2) | スワップは `bg` ワーカーのジョブ (`JobKind::Swap`) が **`FileSystem` Port** を `SaveOptions { private: true, state_file: true, expected: Expect::Any, .. }` で使って書く (原子的保存で置き換える)。緊急退避とは書き手が異なるが、本文と manifest の形式 (下記) と、それを作るシリアライズの関数は共用する。書込中のスワップはキャンセルせず、完了後に最新で 1 回だけ再実行する (§9.1) |
| 「退避先に保存」の書き手 | 保存の失敗の後に利用者が選ぶ「退避先に保存」(03 §9.7 (e)) は `bg` ワーカーのジョブ (`JobKind::WriteRecovery`、§9.3) が **`FileSystem::write_recovery`** (§4.5) を呼んで書く。その eve-platform の実装は、緊急退避の書き手 (`StateRescue`。下の「書く順」の 2 段) を `reason = "user_save"`・予算 30 s で呼び、`state_dir/recovery/rescue/<UTC timestamp>-<pid>/` (名前・`created_at`・代替の退避先は書き手が決める。`state_dir` を使えないときは代替の退避先の `rescue\`、05 §7.5) に緊急退避と同じ形式で書く。最後の manifest は予算に依らず fsync し (Unix はディレクトリも)、`complete = true` (全文書が `written = true`) で誤りが無い (最後の manifest の fsync の失敗を含む) ときだけ成功を返す (それ以外は `FsError`)。結果は `JobResult::RecoveryWritten { path }` |
| 応答しない退避先 (v0.6 の M36、Issue #683) | 「保存を中止して終了」の退避で、状態ディレクトリに触れるジョブ (03 §9.7.1 の (b) の表。`WriteRecovery`・`Swap`・`Save` など) がまだ終わっていない (`Editor::state_dir_busy`、§5.4) ときは、状態ディレクトリが応答しないかもしれない (終わりは先に最大 2 秒待っている。03 §9.7.1 の (c)、Issue #710)。Host は `RescueWriter::write_avoiding_state_dir` を呼び、書き手は状態ディレクトリに (ログも含めて) 触れずに **代替の退避先 (05 §7.5) に先に書く**。全文書を OS に渡せたら、それで終える (終了時の stderr は代替の退避先を示す)。代替の退避先を使えない・一部しか渡せないときは、通常の書き方 (状態ディレクトリが先) でも書き、渡せた文書の多いほうの結果を示す。**残る制約**: 代替の退避先も使えない、または代替の退避先も同じ応答しないボリュームにあるときは、メインスレッドが書込で止まり、終了しない。そのときは外からの終了 (端末を閉じる・プロセスの終了) が要る (止める前に書けた分は残る)。書込を別のスレッドに出して待ちを打ち切る方式は採らない (書き終えていない退避を捨てて終わり得るため)。シグナル・コンソールを閉じる・パニックの退避は、予算のある今までの書き方のまま |
| 1 回だけ実行する規則 | 退避は **プロセスで 1 回だけ** 実行する。状態は原子変数の 3 値 `EmergencyState { Idle, Writing, Done }` で、`Idle → Writing` の CAS に勝った経路だけが書き、書き終えたら (または時間予算を超えたら manifest を `complete = false` のまま) `Done` にする。**書き手そのものは経路ごとに独立した `catch_unwind` で包む**: 書き手がパニックしても (メインの `catch_unwind` の後の二度目のパニックを含む)、書けた分の manifest を残したまま `Done` を立てて (Condvar に通知して) 端末の復元へ進む (`Done` を立てずに抜けると、CAS に負けた経路が予算いっぱい待ち、端末の復元が遅れる)。巻き戻しの途中のパニック (Drop の中のパニック) は abort になり捕まえられないので、書き手は Drop で失敗し得る処理を持たない。CAS に参加するのは **メインの `catch_unwind`、`HostMsg::Fatal` を受けたメイン (と、下の「保存を中止して終了」で退避するメイン)、受信スレッド (シグナルスレッド、コンソールハンドラ (`CTRL_CLOSE_EVENT` 等)、セッション終了通知)** だけで、パニックフックは参加しない (§11.2)。**CAS に負けた経路はすべて、`Done` になるまで (またはその経路の時間予算が尽きるまで) 待ってから** 端末復元・`exit` / `_exit`・ハンドラからの復帰に進む。負けた側が先に終了すると書込中のスレッドごとプロセスが終わり、manifest が `written = false` のまま、または本文が途中で切れる (例: SSH 切断で SIGHUP と入力の EOF (`Fatal`) がほぼ同時に届く)。待ちは時間付き (Condvar の `wait_timeout`。書き手は `Done` を通知する瞬間だけ mutex を取り、書込中は持たない)。**CAS に負けた側は勝った側の完了を最大 5 s 待つ** が、その経路の退避の段の上限 (下の「終了の順序と時間予算」の表が正本: CTRL_CLOSE・セッション終了は受信から 3.5 s、シグナルは 2.5 s、Fatal・パニックは 5 s) が先に来ればそこで待ちを打ち切って次の段へ進む (合計の上限は CTRL_CLOSE・セッション終了 4.5 s、シグナル 5 s、Fatal・パニック 5 s)。ユーザー操作の終了 (`app.quit`) は FR-107 の確認を経るので通常は退避しないが、`ui.confirm.quit_saving` で **「保存を中止して終了」を選んだ場合は dirty な文書を退避する** (中止した保存の内容を失わないため。§9.6。同じ「1 回だけ」の規則に従う) |
| 本文形式 | **内部 UTF-8 のまま、改行を正規化しない (CR/CRLF/混在を保持)、不正バイトの PUA エスケープも保持**。LF への正規化は改行情報を失うため行わない。保持方式の記録の元のバイト列 (03 §8.7.1) は書かない (v0.4。manifest の形式は変えない。復旧を適用した文書は「保持なし」になる) |
| メタデータ | `manifest.toml` (**形式の版を持つ**。スキーマは下記) に文書ごとの元パス (表示用と生バイト)、encoding、BOM、`default_eol`、改行の混在、エスケープ有無、revision、**書込完了フラグ**。復旧時はこの情報で元の形式に戻して開く。**この形式を v0.1 で確定し、v0.2 のスワップ (swap-lite) と復旧 UI が同じ形式を使う** (スワップは「定期的に呼ばれる緊急退避」として小さく作る。書き手は上の「スワップの書き手」) |
| 配置 | `state_dir/recovery/<timestamp>-<pid>/<n>-<basename>.txt` + `manifest.toml` (配置・命名・権限の正本は 05 §7.5)。作成は所有者のみ (NFR-505。eve-platform の Host 部品が `SaveOptions.private` と同じ権限で作る) |
| `state_dir` を作れないとき | 読み取り専用のホーム等で `state_dir` を作れない場合は、OS の一時ディレクトリの下の利用者専用のディレクトリ (v0.1 の Windows は `%TEMP%\eve-recovery-<SID>\` を所有者のみの DACL で、v0.2 の Unix は `$TMPDIR/eve-recovery-<uid>` を 0700 で作る。既にあれば所有者と権限を確かめ、違えば使わない。05 §7.5) に書く。それも作れなければ退避できなかったことを終了時に stderr へ出す。どちらの場合も実際の退避先を終了時のメッセージに示す (提案、OQ-163) |
| 書く順 | **小さい文書から**、**2 段** で書く (2026-11-07、Issue #342、PO の決定)。fsync (Windows の `FlushFileBuffers`、macOS の `F_FULLFSYNC`) は時間予算で打ち切れず、負荷の下では 1 回で秒単位かかり得る。一方、プロセスの強制終了 (Windows の `CTRL_CLOSE_EVENT` は約 5 秒で OS が終わらせる。`TerminateProcess`・`SIGKILL`) では、`write` で OS に渡した内容は残る。fsync が守るのは電源断 (下の「未対応経路」で要件の外) だけなので、まず全文書を OS に渡し、fsync による確定は予算の残りで行う。(1) **段 1 (OS に渡す。fsync しない)**: ディレクトリを作る → 文書 n を載せた manifest (`stored = false`・`written = false`) を rename で置き換える → 本文を書く (チャンクを書きながら XXH3-64 を計算する) → 文書 n に `stored = true` と `xxh3` を載せた manifest を rename で置き換える (次の文書 n+1 を載せる manifest が兼ねる。最後の文書の分は、段 2 の最初の fsync の前に rename する)。(2) **段 2 (確定。予算の残りで、小さい文書から)**: `stored = true` の本文を 1 つずつ fsync し、戻るたびにその文書を `written = true` にした manifest を rename で置き換える (この manifest は fsync しない。最後の文書の分は最後の manifest が兼ねる)。最後に manifest を fsync して rename し、Unix では退避ディレクトリとその親を fsync する (Windows はディレクトリを flush しない。ディレクトリの fsync の失敗は `complete` を変えない)。最後の manifest を書く時点で予算が尽きていれば、その manifest も fsync せずに rename し、ディレクトリも fsync しない (強制終了の前に rename を終えるため。「退避先に保存」は予算に依らず fsync する)。最後の manifest の fsync が失敗したら、fsync なしでもう一度 rename する (その版の内容は真)。書き手が返す件数 (`stored` / `written`) は、rename に成功した最後の manifest に載っている数にする (manifest に載らなかった文書を退避したと報告しない)。段 1 の本文のファイルは書いたら閉じ、段 2 でパスから書込可で開き直して fsync する (全文書のファイルを開いたまま持たない。開き直しの失敗はその文書の fsync の失敗と同じ扱い)。`complete = true` は全文書が `written = true` になったときだけ立てる。段 1 で予算が尽きたら段 2 には入らない。**不変条件**: どの版の manifest も、rename した時点で真のことだけを載せる (`stored = true` は本文の `write` がすべて戻った後、`written = true` は本文の fsync が戻った後)。段は経路で分けない (段 2 も全経路で予算の残りで行う。「退避先に保存」(`user_save`) の eve-platform の実装 (`FileSystem::write_recovery`) はこの書き手を予算 30 s で呼んで段 2 の最後まで走らせ、`complete` を条件に成功を返すので、確定性は 2 段にする前と変わらない)。**スワップ (03 §10.2) の書き方は 2 段にしない** (本文と manifest をそれぞれ fsync してから rename する。05 §7.5)。**manifest の更新は原子的に行う**: 同じディレクトリの一時ファイル (`manifest.toml.tmp`) に書いて rename (Windows は `MoveFileExW` の `MOVEFILE_REPLACE_EXISTING`) で置き換える (一時ファイルを fsync するのは段 2 の最後の版だけ)。上書きの途中で強制終了されても、直前の版の manifest か新しい版のどちらかが残る (電源断の後は、fsync していない版が古い版・空・壊れたものになり得る。下の「manifest が壊れている・無いとき」)。§4.5 の「`ReplaceFileW` が失敗しても `MoveFileExW` 等へ切り替えない」は **利用者のファイルを置き換える保存** の規則であり、recovery ディレクトリ内でエディタ自身が作る manifest の更新には当たらない (manifest は属性・ACL・ADS を保つ必要が無く、ここでは最初から `MoveFileExW` を使う)。**書く前に退避先の空き容量を確かめ**、足りない文書は後回しにして書ける分から残す (提案)。**各書き手は独立の `catch_unwind` で包み**、1 文書の書込がパニックしても残りの文書の退避と端末の復元へ進む (05 §11 の「書き手は経路ごとに独立した `catch_unwind`」)。秘密ファイルパターンに一致する文書 (`sensitive`) の扱いは下の「機密」の行と manifest のスキーマに従う。**時間予算の確かめ** (2026-11-07、Issue #342): 予算は受信の時刻から数え (`received` は受信スレッドのコールバックに入った時刻 (`NonInteractiveShutdown::run` の頭) で、OS が配送するまでの遅れは含まない。パニックは捕捉の時刻、Fatal はメインが `HostMsg::Fatal` を受けた時刻)、段 1 では各文書の頭・本文を作る前・本文のチャンクの間に、段 2 では各本文の fsync の前に確かめる。過ぎていたら、OS に渡した分 (`stored`) と確定した分 (`written`) を載せた最後の manifest (`complete = false`) を書いて打ち切る (最後の manifest は予算を過ぎても書く)。fsync などの同期の I/O の途中では打ち切れない (別スレッドで待つ形は今後の改訂で扱う)。最後の文書の `stored` / `written` は、最後の manifest が載せる。そのため最後の manifest が書けなければ、最後の文書は manifest でそれらが立たないまま残り (本文は残る)、退避は完了にしない (`complete = false` を返し、誤りを立てる)。段 2 の 1 文書の fsync の失敗は、その文書を `stored = true`・`written = false` のまま次の文書へ進む (段 1 の書込の失敗と同じく、時間切れだけが中断)。**段の記録**: 書き手は各段 (ディレクトリ・manifest・本文・OS に渡した分の manifest (段 2 に入る前に最後の文書の `stored` を載せる版)・確定 (段 2 の本文の fsync)・最後の manifest) の受信からの時刻を、受信から 500 ms を過ぎた後の段と書き終えられなかったとき (OS に渡した件数・確定した件数と、理由の時間切れ・書込の失敗を添える) に状態ディレクトリのログ (05 §7.3) に書く。外から終わらされ得る経路 (CTRL_CLOSE・セッション終了・シグナル) では、速くても始めた時点の 1 行 (受信から何 ms で始めたか) と各段の 1 行 (8 行まで) を書く (早くに終わらされても、どこまで進んだかが残る)。経路は CAS に勝った経路の `reason` で決まる (例: SIGHUP と入力の EOF が同時に届いてメインの `Fatal` が勝つと、この 2 種の行は出ない)。時間切れの印は積むだけで、最後の manifest を書いた後にまとめて書く (打切りから最後の manifest までの間にログの書込を挟まない)。ログのファイルは退避の中で 1 回だけ開いて追記だけで書き (ディレクトリの確認・ローテーションは開くときの 1 回)、fsync しない。開けなければログを諦めて退避を続ける |
| manifest が壊れている・無いとき (読み手) | 強制終了の後は、直前の版か新しい版のどちらかの manifest が残る (上の「書く順」)。**電源断の後** は、fsync していない版 (段 1 と段 2 の途中の版) が古い版・空・壊れたもの・無いものになり得る (段 2 の最後の版を fsync した後は起きない)。読み手 (v0.2 の復旧 UI) は、manifest を解析できない・無いディレクトリでも本文ファイル (`*.txt`) を一覧し、「形式不明の退避」として場所を示す (文字コード・改行の情報が無いので UTF-8 のまま開く)。ディレクトリを変更・削除しない。フィクスチャは 09 §3.4。v0.1 の起動時の案内は中身を読まないので、manifest の有無・状態に依らず名前の形に合うディレクトリを `msg.recovery.found` / `found_rescue` で示すだけ (§9.3) |
| Windows のログオフ/シャットダウン | **v0.2、ベストエフォート** (v0.1 は既知の制約、01 §4.6)。前提: (1) crossterm 0.29 は Windows で user32 を静的にインポートしているので、user32 は起動時から読み込まれている。(2) `CTRL_LOGOFF_EVENT` / `CTRL_SHUTDOWN_EVENT` は対話的なアプリには届かない (サービスだけ)。(3) メッセージ専用ウィンドウ (`HWND_MESSAGE`) はブロードキャストを受けないので `WM_QUERYENDSESSION` が届かない見込み。方式: 起動時に eve-platform の専用スレッドで **非表示のトップレベルウィンドウ** (メッセージ専用ではない) を作り、`WM_QUERYENDSESSION` を受けたら退避を開始し (`ShutdownBlockReasonCreate` で理由を示す)、`WM_ENDSESSION` (wParam = TRUE) では退避の完了 (または時間予算) を待ってから戻る。退避は上の「1 回だけ」の規則に従う。作成は起動経路をブロックしない (§9.5)。猶予は対話的なアプリの既定 5 s (20 s はサービスの値)。S-11 で受信を実測し (Windows Terminal / ConPTY がログオフ時に `CTRL_CLOSE_EVENT` を送るかも確かめる)、確認できなければ「Windows のログオフ・シャットダウンでは未保存の内容が退避されないことがある」を既知の制約 (01 §4.6) のまま残す。OS 別の手順は 05 §11.2。**M9d で実装した** (reason は `session_end`。到達の実測 (S-11) は 2026-10-31 に済み: サインアウト・シャットダウン・再起動で、Windows Terminal と conhost の両方で退避が書かれた。05 §11.2) |
| 復旧 (v0.1) | 起動時に退避の場所 (`msg.recovery.found`、「退避先に保存」の退避だけなら `msg.recovery.found_rescue`。中身は読まない、§9.3) を表示し、利用者が手で開く。走査は `open_initial` が投入する `io` のジョブ `JobKind::RecoveryScan` が `FileSystem::list_recovery_dirs` (§4.5) で行い、結果 `JobResult::RecoveryFound` を main が示す (§9.3 の採否表。メインスレッドも Host も自分ではディレクトリを読まない)。適用 / 別バッファで開く / 破棄を選べる復旧 UI は v0.2 (スワップと同じ UI)。30 日を超えた退避の削除は v0.2 の復旧 UI で確認を得て行う (v0.1 は起動時の通知だけで、自動では消さない) |
| 機密 | 退避は P1 (データを失わない) を優先し、秘密ファイルパターン (パターンの正本は 07) に一致する文書も対象に含め、manifest の文書に `sensitive = true` を付ける (`DocSnapshot.sensitive`)。終了時のメッセージと復旧の案内で退避先パスを示し、削除を促す (スワップの既定除外とは扱いが異なる、OQ-109) |
| 未対応経路 | SIGKILL・OOM (Rust では abort になり unwind しない)・電源断では退避できない。v0.1 はリスク受容を明記し、スワップは v0.2 (OQ-42) |

**終了の順序と時間予算 (正本)**: 時間は受信 (シグナル・コンソールイベント・セッション終了通知) からの経過。各段は合計の上限の残りの範囲で行い、上限に達したら次の段へ進む (退避は manifest を `complete = false` のまま残す)。1〜4 は §9.6 の手順 1〜4 と同じ順で、5 の stderr は最後に出す (§9.6 の表、§6.3 の `Effect::Quit`。例外は通常終了の段 3 の前に出す保存の完了待ちの 1 行)。

| 段 | シグナル・外部からの CTRL_C / CTRL_BREAK (v0.1)、SIGTERM / SIGHUP 等 (macOS / Linux を出荷する版) | `CTRL_CLOSE_EVENT` (v0.1)・セッション終了 (v0.2) | パニック・`HostMsg::Fatal` (メイン) | 通常終了 (`app.quit` / `Effect::Quit`) |
|---|---|---|---|---|
| 1. 退避 (受信スレッド。パニック・Fatal はメイン) | 直ちに書く。最大 2.5 s (`Done` まで。CAS に負けたら `Done` を待つ) | 直ちに小さい文書から書く。最大 3.5 s | メインが書く。最大 5 s (CAS に負けたら `Done` を待つ。待ちも同じ 5 s の内) | 行わない (FR-107 の確認を経る)。ただし `ui.confirm.quit_saving` で「保存を中止して終了」を選んだときは、メインが保存の cancel の後に dirty な文書を退避する (時間予算なし。状態ディレクトリに触れるジョブが終わっていなければ、上の「応答しない退避先」のとおり代替の退避先に先に書く。書き終えてから 4 へ。実装は、期限の計算が溢れない 24 時間の上限 `RESCUE_BUDGET_UNBOUNDED` で「なし」を表す) |
| 2. `HostMsg::Signal` の送信とメインの終了待ち | 送信し、メインの終了を **最大 2 s** 待つ。メインは退避の `Done` を待つ → `Frontend::restore` → 置換中フラグを待つ → 終了 | 送信だけで **待たない** | — (メイン自身が終了する) | — (メイン自身が終了する) |
| 3. 置換中フラグの待ち (利用者のファイルの `ReplaceFileW` と直接上書きの書込の間だけ上がる計数、§9.6 手順 3) | メインが終わらなかったとき、受信スレッドが 4 の 200 ms を残した範囲で待つ | 受信から t = 4.3 s まで待つ (残りの 0.2 s はログの flush とハンドラからの復帰。05 §11.2) | 4 の後に、合計の上限 5 s の残りの範囲で待つ (残りが 0 以下なら待たない)。待つのは退避の完了から最大 1 s まで | 4 の後に **タイムアウトなし** で待つ。フラグが上がっていれば、待つ前に stderr へ `stderr.quit.waiting_save` (「保存の完了を待っています: {path}」) を出す (§9.6。5 より前に出る唯一の行) |
| 4. 端末の復元 | メインが終わらなかったとき、受信スレッドが `emergency_restore` (使い捨てのスレッドを最大 200 ms 待つ) → `128+n` で終了 | 行わない (ハンドラから戻る) | `Frontend::restore` (3 の前) | `Frontend::restore` (3 の前) |
| 5. stderr (`Effect::Quit.stderr` と `stderr.recovery.*`、04 §15.2) | メインが終了するときはメインが 3 の後に `stderr.recovery.*` を出す。受信スレッドが終了するときは 4 の後、`128+n` の終了の前にベストエフォートで 1 回出す (合計の上限の内) | 行わない (コンソールごと閉じられる) | 3 の後、クラッシュログを書いてから出す (`panic.*` と `stderr.recovery.*`。行の順は 04 §15.2) | 3 の後に出す (`Effect::Quit.stderr` の行と、退避したときの `stderr.recovery.*`。§6.3) |
| **合計の上限** | **5 s** | **4.5 s** (OS の猶予 5 s の内側) | **5 s** (パニックの捕捉または `Fatal` の受信から。退避 + 置換中フラグの待ち) | なし (確認と保存ジョブの完了待ちを除き、置換は通常数 ms) |

- パニックと `HostMsg::Fatal` はメインが退避 (最大 5 s、CAS に負けたら `Done` を待つ) → `Frontend::restore` → 置換中フラグの待ち (合計 5 s の残りの範囲で、退避の完了から最大 1 s。残りが無ければ待たない) → クラッシュログ → stderr (`panic.*` と `stderr.recovery.*`) → 終了 の順で行う (上表の列)。
- 各段の OS 別の実装と、上限の中での時系列は 05 §11 (本表の値を再定義しない)。

**manifest のスキーマ (版 1)**: v0.1 で確定する公開面 (ファイル形式) で、v0.2 のスワップも同じ形式を使う。キーの追加は版を上げずに行ってよい (読み手は未知のキーを無視する)。意味の変更・必須キーの追加は `format_version` を上げる。

```toml
format_version = 1                    # 必須。読み手 (v0.2 の復旧 UI) が知る最大の版より大きければ本文を読まず、退避の場所だけを示す (古い版で新しい退避を開いた場合)
created_by = "evoeditor 0.1.0"              # 必須。書いたプログラムと版
created_at = "2026-10-15T12:34:56Z"   # 必須。UTC、RFC 3339
reason = "signal"                     # 必須。panic | signal | console_close | session_end | fatal | quit_aborted_save (「保存を中止して終了」、§9.6) | user_save (「退避先に保存」、§9.3 の WriteRecovery、03 §9.7 (e)) | swap (v0.2)
complete = false                      # 必須。全文書が written = true になったら true (時間切れ・書込の失敗なら false のまま)
pid = 1234                            # 任意 (スワップだけ、v0.2)。書いたプロセスの pid。復旧が「他のインスタンスが開いている」と残骸を分ける (03 §10.3)
started_at_secs = 1792586000          # 任意 (スワップだけ)。そのプロセスの作成時刻 (UNIX 秒)。pid の再利用と区別する。`started_at_nanos` が続く

[[document]]                          # 小さい文書から順に。段ごとに manifest 全体を一時ファイルに書き直し、rename で置き換える (fsync は段 2 の最後の版だけ。上の「書く順」)
file = "1-notes.txt"                  # 必須。退避した本文のファイル名 (manifest からの相対)
path = "/home/u/notes.txt"            # 任意。元パスの表示用 (無題の文書は無し)
path_bytes = "L2hvbWUvdS9ub3Rlcy50eHQ="  # 任意。元パスの生バイト (base64。Unix の非 UTF-8 のパス、Windows の不正 UTF-16)
untitled_name = "Untitled-1"          # 任意。無題の文書の表示名
encoding = "Shift_JIS"                # 必須。WHATWG の文字コード名 (本文は常に UTF-8 で、この名前は元の形式に戻すため)
bom = false                           # 必須
default_eol = "crlf"                  # 必須。lf | crlf | cr
eol_mixed = false                     # 必須
final_newline = true                  # 必須
pua_escaped = false                   # 必須。不正バイトの PUA エスケープを含むか (v0.4 の M23 から、本文のエスケープ文字が encoding のバイトか = escape_encoding == Some(encoding)。03 §8.3.1)。読み手はキーが無い・値が読めないときは偽とする。意味を変えても format_version は上げない (v0.3 までの書き手が true を書く文書 (invalid_bytes > 0) は常に読み取り専用で、スワップは読み取り専用の文書を書かないので true の古いスワップは無い。古い読み手はこのキーを読まない)
revision = 42                         # 必須
len = 12345                           # 必須。退避した本文のバイト数
written = true                        # 必須。本文の書込と fsync を終えたら true
stored = true                         # 任意 (無ければ false。2026-11-07 に追加)。本文の len バイトをすべて OS に渡した (write が戻った) ら true。written = true の文書も true。スワップは書かない
xxh3 = "9e1a2f0c4b7d3e58"             # 任意 (stored = true のときだけ)。本文の XXH3-64 (16 進 16 桁、小文字)。読み手が書きかけを見分ける
sensitive = false                     # 任意 (無ければ false)。秘密ファイルパターン (正本は 07) に一致した文書と、標準入力から読んだ文書 (v0.4 の M25。常に true)。読み手は復旧の案内で削除を促す
```

読み手 (v0.2 の復旧 UI) は、`format_version` が知る最大の版より大きい manifest を見たら、本文を読まずに退避の場所だけを示し (`msg.recovery.unknown_format`、04 §15.2)、退避ディレクトリ (manifest・本文) を **変更・移動・削除しない** (05 §7.5 (a))。v0.1 の起動時の案内は manifest を読まないので版を区別せず、`msg.recovery.found` / `found_rescue` で場所を示すだけで、同じく何も変えない (§9.3)。検査は [09 §3.4](09-testing-quality.md#34-l3-ヘッドレス統合テスト-eve-testkit) (未知のキー付きのフィクスチャ。ゲートは G1c)。

**文書ごとの読める・書きかけの判定 (読み手の規則、2026-11-07)**: (1) `written = true` の文書は読める。(2) `written` が `false` で `stored = true` の文書は、本文のファイルのバイト数が `len` と一致し、その XXH3-64 が `xxh3` と一致すれば読める (段 2 の確定の前に強制終了された。電源断の後は一致しないことがある)。一致しなければ書きかけ。(3) どちらでもなければ書きかけ (本文が途中で切れているか、無い)。`complete` は全文書が (1) であることを示すだけで、`complete = false` でも (1)・(2) の文書は読める。今の版には退避の manifest を読むコードが無い (起動時の案内はディレクトリ名だけを見る、§9.3)。スワップの読み手 (03 §10.3) は `swap/` だけを読み、`written = true` だけを使う (スワップは `stored` / `xxh3` を書かないので、この規則は変えない)。

#### 11.2.2 メモリ不足とスタックオーバーフロー

- 安定版の Rust ではメモリ確保の失敗をフックできず、OOM は abort になって退避されない。そこで **サイズを利用者が決める確保** (貼り付け、クリップボードの読取、読込用の事前確保、大きな選択の文字列化) には `try_reserve` を使い、失敗したら「メモリが足りないため中止した」とメッセージを出して続行する。巨大ファイルを開く前の警告 (OQ-05) と組み合わせて、OOM で abort する経路を減らす。
- スタックオーバーフローは SIGSEGV で abort になり退避されない。**利用者のデータの大きさに比例する再帰を書かない** (ChangeSet の合成、履歴の走査、正規表現の AST、設定のネストは反復で書く)。レビューのチェックリスト (09) に含める。**例外は、tree-sitter の文法の C のコード** (v0.6): 入れ子の深さに比例して再帰する文法がある (C・Go の `{*` の繰り返しで、S-27 では 2 MiB のスタックがあふれた)。変えられないので、構文だけの大きさの上限 (1 MiB、03 §11.2) と、構文のレーンの 128 MiB のスタック (§9.1) で抑え、1 MiB の最悪の入力の試験 (09) で確かめる。
- **C のコードの中断** (v0.6、tree-sitter と文法): `abort`・`assert`・確保の失敗は Rust のパニックではなく、`catch_unwind` も緊急退避も通らない。スワップに書いた分だけが残る (01 §4.6、ADR-0015)。C の `assert` は生かす (`NDEBUG` を付けない)。構文を切る設定のときは、C のコードを呼ばない。

### 11.3 ログ

- core と bin は `tracing` のマクロだけを使う (購読者がいなければほぼ無コスト)。`eve-host` は **自前の最小の購読者** を持つ: warn 以上 (設定で変更可) のイベントをログスレッドへ送り、ファイルは最初のイベントで開く (起動経路で state_dir の作成や open をしない)。tracing-subscriber / tracing-chrome は `bench-trace` feature でだけ使う (ADR-0012)。
- **TUI 動作中は stdout/stderr に出さない**。
- 出力先・ローテーションの正本は 05 §7.3 (OS 標準の状態/ログディレクトリ、サイズローテーション)。クラッシュログは最新 20 件を残す。
- **複数のインスタンスとローテーション** (本書は要件だけを書き、手順は 05 §7.3): 同じログファイルを複数のインスタンスが開いていても、どれかのローテーション (改名・削除) が他のインスタンスに妨げられず、他のインスタンスが改名後の古いファイルに書き続けないようにする。(1) 本番の `LogSink` (§9.2) は Windows でログファイルを `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` で開く (共有に `FILE_SHARE_DELETE` が無いと、他のインスタンスの改名・削除が失敗する)。(2) 書き込む前に、開いているハンドルのファイルの同一性 (ファイル ID) とログのパスが指すファイルの同一性を比べ、違えば (他のインスタンスがローテーションした) 開き直してから書く (比べるのは書込のたびだが、書くのは warn 以上だけなので頻度は低い)。
- レベル: 既定 `warn`。環境変数 `EVE_LOG=<level>` (レベル名のみ) で変更 (設定キー `log.level` と `--log-level` は v0.2)。
- **プライバシー**: 文書本文・選択テキスト・AI プロンプト本文・API キーをログに出さない (NFR-504)。デバッグ用に本文を出す設定は明示 opt-in かつ起動時に警告。
- 性能計測: `tracing` の span で主要処理を計測し、`bench-trace` ビルドでは JSON lines を `EVE_TRACE_FILE` に出力する (09 §5)。計測用ビルドは release + `test-hooks` + `bench-trace` (§4.1 の cargo feature の注)。

## 12. 後続文書との責務境界

### 12.1 文書と crate の対応

| 文書 | 主対象 crate | 決めること | 決めないこと (他文書の責務) |
|---|---|---|---|
| **03-core-design** | eve-text, eve-encoding, eve-core | `TextStorage` の API と ropey の使い方、位置変換、書記素/単語境界 (日本語の単語移動含む)、ChangeSet/Transaction の形式と合成、Undo の結合規則と上限、Selection の正規化と写像、文字コード判定アルゴリズムと往復保証 (不正バイト保持)、改行コード処理、ファイル読込/保存の **論理手順** (デコード・エンコード・チャンク化・進捗)、文書内検索、Revision とジョブ結果の採否規則、表示幅・折り返しのアルゴリズムと既定値、**幅危険書記素の分類**、**意味的 UI モデル (Overlay/Panel/Message) の状態と操作の詳細**、`Origin` の列挙、AI Proposal に対して core が提供する演算 | 原子的置換の OS 実装 (05)、描画と端末実測の幅補正 (04)、設定項目名 (07)、Port の trait (02)、Proposal の型 (02)、境界型の契約規則 (02 §8.4) |
| **04-tui-design** | eve-tui (+ Frame の TUI 解釈) | 画面構成とレイアウト既定値、Frame → ratatui の変換、**色深度の判定表** と TUI の色の最終防衛、端末能力判定、crossterm イベント正規化 (キーの癖、Text の集約)、既定キー割当 (07 カタログの「既定キー」列の設計) とヒントバー、各 UI 部品 (パレット・ダイアログ) の見た目と操作、マウス、同期出力、端末インジェクション対策の出力側、幅の端末実測補正と不一致時の再描画、テーマのロール表と 4 段の値 (07 §8 と共同) | キーマップの **書式** (07) と **解決意味論** (02 §7.2)、コマンドの意味 (03/各文書)、CommandId (07) |
| **05-platform** | eve-platform, eve-host の OS 依存部 | Ports の **OS 別実装規則** (trait は 02 §4.4/§4.5) とエラー写像・再試行、原子的保存の OS 別手順、保存中フラグ、権限/ACL/シンボリックリンク、パス (長いパス・UNC・非 UTF-8)、設定/状態/ログのディレクトリ、クリップボードの Host 側実装、ファイル監視、シグナル/コンソールイベント/セッション終了通知、緊急退避ファイルの配置・命名、端末互換性マトリクス、IME の OS 別注意、終了コード・TTY 取得の OS 差、実行ファイル探索規則、ビルド・配布 (署名・パッケージ) | 文字コード変換 (03)、終了コード表 (07) |
| **06-ai-integration** | eve-ai (+ core の AI 用 Command/UI モデル) | プロバイダ trait とプロトコル、ストリーミング、Proposal の生成・提示・承認フローと状態遷移 (型と失効規則は 02 §10.2.1)、承認 UI モデル、コンテキスト収集ポリシー、除外/伏字化、資格情報、監査ログ、権限モデル詳細 (§10.4 の具体化、External 主体を含む)、MCP / ACP の扱い、**ローカル LLM の接続形態・能力モデル (`LlmCaps`)・トークン予算・キャッシュを活かすプロンプト構築・FIM・制約付き出力・要求の調停・管理モード**、オフライン時の挙動 | 差分表示の描画 (04)、資格情報ストアと子プロセス管理の OS 実装 (05)、AI 設定キーの名前と既定値 (07)、駆動 API のメソッド (02 §10.5) |
| **07-config-extensibility** | eve-config (+ CommandRegistry 公開面) | 設定ファイルの場所・階層・マージ規則、**全設定項目のキー名・スキーマ・既定値 (正本)**、**CommandId カタログ (正本、付録)**、キーマップの書式 (キー表記・コード・when 句・`mod`)、テーマ形式 (4 段) とスコープ名、言語定義、`.editorconfig`、ワークスペース信頼、プラグイン機構 (v1.X) と拡張 API の安定性方針 (Stage D の位置づけを含む)、**CLI 仕様 (引数・終了コード・stdin・`$EDITOR`)**、セッション復元の保存内容、UI 文言のロケール形式 | 既定キーの割当の設計 (04)、キーマップ解決意味論 (02 §7.2)、AI 固有の設定意味 (06、ただし書式は 07) |
| **08-roadmap** | 全体 | 版 (v0.1〜v1.0、v1.L、v1.X) の範囲・順序・完了条件 (01 の要件 ID 単位)、TUI 完成の定義、マイルストーン、**P0 スパイクの検証項目と合否基準 (正本)**、実装着手ゲート、繰り越し記録、1.0 の判定 | 要件の追加 (01 を更新して行う) |
| **09-testing-quality** | 全体 + eve-testkit | テスト階層 (単体/プロパティ/fuzz/ヘッドレス統合/端末 E2E)、ベンチマーク (NFR-1xx の測定方法)、CI マトリクス (OS × アーキ、frontend-parity)、依存規則 (§4.3) の検査、カバレッジ・lint ゲート、リリース判定 | 性能目標値そのもの (01)、シナリオ DSL の書式 (11) |
| **11-dev-workflow** | リポジトリ全体 | 規範行 ID の付け方、`spec:` / `verifies:`、`xtask spec-index` / `trace`、**シナリオ DSL の書式 (正本)**、ヘッドレス駆動の使い方、タスク単位・PR の形・CI の車線、`CLAUDE.md` / `AGENTS.md` / `.claude/`、`docs/ownership.toml`、契約変更要求の運用 | 仕様そのもの (各文書)、構造 (02 §17) |
| **12-licensing-distribution** | リポジトリ全体 | 本体のライセンス方針、OSS として公開する範囲、寄稿ポリシー、依存とアセットのライセンス方針 (配布物ごとの層)、名称・商標の扱い、外部の消費者に対する公開 API の互換規則、TUI の配布・更新の方針 | OS ごとのパッケージ・署名・公証の手順 (05 §18)、境界型の契約規則 (02 §8.4) |

### 12.2 境界をまたぐ型の所有者

| 型 / 概念 | 定義する crate | 詳細を書く文書 |
|---|---|---|
| `InputEvent`, `KeyEvent`, `Frame`, `Style`, `Effect`, `Capabilities`, `EditorEvent` / `OriginKind`, `Query` / `Answer` / `QueryError` / `DocumentInfo` / `WindowInfo` / `LoadStateView` / `ReadOnlyReasonView`, `ByteRange`, `CONTRACT_VERSION`、緊急の端末復元に渡す平文の型 (`RawTermHandle` / `SavedTermMode` / `TermRestoredFlag`、§9.2)、`Effect` の付属型 (`QuitRescue` / `ClipboardTarget` / `StderrLine`、§6.3)、境界型が使う ID 型 (`DocumentId` / `ViewId` / `WindowId` / `Revision` / `ViewRevision` (§8.2) / `ProposalId` / `AiRequestId` / `HunkId` (§10.2.1) / `ChoiceId` (§8.2) / `ClipboardHandleId` / `ClipboardToken` (§6.3) / `ClientId` / `PluginId` (v1.X の予約) / `JobId` / `PanelId`・`PanelRowId` (v0.6 の M41、§8.2.1)) | eve-view | 02 (骨格・正本) → 04 (TUI 解釈) / 03 (意味的 UI モデルの詳細・生成側) |
| `CommandId`, `CommandSpec`, `ContextExpr`, `InvocationSource` | eve-core (`CommandId` は eve-view) | 02 (骨格) → 07 (カタログ・when 変数・参照書式) |
| `Transaction`, `ChangeSet`, `Origin` | eve-text / eve-core (`Revision` の型は eve-view。eve-text の `Snapshot` は Revision を持たず、対にするのは Document、§5.3) | 03 |
| `ClipboardText` (`Effect::SetClipboard` の中身) | eve-view (`Inline(String)` / `Handle(ClipboardHandleId)` の serde 可能な列挙) / eve-core (ハンドルの表と `Editor::take_clipboard`) | 02 §6.3 |
| `Editor` の公開 API、`InitialFile`、`DocSnapshot`、`HostReport` / `ClipboardFailure` | eve-core | **02 §5.4 (正本)** |
| `ReadOnlyReason` / `ReadOnlyReasons` | eve-core | 02 §5.1 (型の形) → 03 §9.6 (変種・解除・表示の優先順の正本) |
| `JobRequest` / `JobKind` / `JobOutput` / `JobResult` / `JobError` / `run_job` / `OpenOptions` (確認の回答と読み取り専用の理由の表を含む) / `SaveMethodRequest` / `ConfirmAsk` / `DecodeError`、結果の採否表 | eve-core (ジョブ本体も eve-core。実行は eve-host のワーカー、テストは `ManualJobSpawner`) | **02 §9.3 (正本)** → 03 (各ジョブの手順) |
| `Range`, `Selection` (データと写像) | eve-text | 03 |
| `ByteRange` (同名の 2 つの型) | eve-text (`ByteOff` (usize) の組。ChangeSet・検索・Decoration 等の内部の範囲、03 §19) と eve-view (`{ start: u64, end: u64 }`。境界型 (`Query` / `Answer` / `EditDelta` / `Hunk`) の範囲、§10.1) | 変換は eve-core だけが行う: eve-text → eve-view は usize → u64 (損失なし)、eve-view → eve-text は文書の長さと UTF-8 の境界を検査してから変換し、外れたら `QueryError::RangeOutOfBounds` 等で拒否する (32 ビットの環境で usize に収まらない値も同じ)。eve-core の外 (frontend・eve-protocol) は eve-view の型だけを見る。コードでは `eve_text::ByteRange` / `eve_view::ByteRange` と crate 名で区別する |
| `FsPath`、`ReplacingCount` (置換中フラグの計数) | eve-core | 02 §4.4 (FsPath と eve-view の String のパスの変換規則を含む) |
| `RecoveryDirEntry` | eve-core (Port の型) | 02 §4.5 → 05 §7.5 (場所と命名) |
| 文字コード判定・照合・エスケープ | eve-encoding | 03 §8 (アルゴリズム)、02 §13.4 (方式) |
| Ports trait (`FileSystem` / `Clock` / `JobSpawner` / `Paths`)、`Ports` / `JobPorts`、`Tick` / `Millis`、`CancelToken`、`InflightRecord` / `InterruptedSave` / `InterruptedMethod`、`ThreadGuard` の印と `assert_not_main_thread_fs()` | eve-core (`HostTasks` は eve-host) | **02 §4.4 / §4.5 (trait・型・エラー分類の正本)** → 05 (OS 別実装規則) / 03 (呼出し手順) |
| `Frontend` trait / `Host` / `HostMsg` / `InputSink` / `HostBuilder` / `RescueWriter` / `LogSink` / `EmergencyRestoreInfo` | eve-host (緊急の端末復元の実行は eve-platform の Host 部品。`ClipboardProvider` の trait は eve-platform が定義し eve-host が再公開。`RescueWriter` の trait は eve-core が定義し、eve-platform が実装する) | 02 §9.2 / §9.6 (正本) → 04 (TUI の実装)、05 §11 (OS 別の復元) |
| `Proposal`, `Hunk` | eve-view (型) / eve-core (演算) / eve-ai (生成) | **02 §10.2.1 (型・失効規則の正本)** → 06 (フロー・UI・プロトコル) / 03 (演算) |
| `EditorEvent::DocumentChanged` の `EditSummary` / `EditDelta` | eve-view (型。v0.1 は予約のみ) / eve-core (ChangeSet から生成。v1.L) | **02 §10.1 (正本)** → 03 (生成)、06 (キャッシュ境界・補完の破棄に使う) |
| `LlmCaps`、`AiEvent::RuntimeStatus` | eve-core (`AiService` の型) / eve-ai (検出) | **06 §4.4 (正本)** |
| 権限 | eve-core | 02 §10.4 (骨子) → 06 (AI)、07 (プラグイン) |
| `EmergencySnapshot`、緊急退避の manifest | eve-host | 02 §11.2.1 (方式とスキーマの正本) → 05 (OS 別の書き手・配置・命名)、03 §10.1 (core 側の契約) |
| 設定値の型 (`ResolvedConfig`、テーマの 4 段 Style 表) | eve-config | 07 |
| UI 文言 (`MessageKey` と同梱の言語ファイル。v0.1 は `ja` のみ) | `MessageKey` の型: eve-core (Frame には解決済みの文字列だけが入る、§8.2)。同梱の言語ファイルの解析・検証: eve-config (v0.5 の M29 からは、`xtask gen-locales` が eve-config の解析 (`Catalog::parse`) で生成した静的な表 `locales_gen.rs` を埋め込み、起動時に解析しない。07 §17.1。v0.4 までは `include_str!` の原文を起動時に解析した)。MessageKey → 文字列の解決: eve-core (Frame 生成時)。v0.1 は言語を `ja` に固定し、言語の選択 (eve-config) と OS ロケールの検出 (eve-platform、05 §6.1) は英語 UI を同梱する v0.2 で入れる (確定 (ユーザー回答)、OQ-21)。言語を足すときは言語ファイルを足すだけで、MessageKey と解決の経路は変えない。v0.4 のユーザーの言語ファイル (`<config_dir>/locales/<lang>.toml`、07 §17.4): 読むのは bin (起動時に 1 回。`config.reload` では読み直さない)、検査と同梱の文言への重ね合わせは eve-config (I/O をしない。検査は `xtask i18n` と同じ関数)、core は重ねた表 (`Arc`) を持って解決する。言語ファイルの診断の文言と、端末を戻した後に bin が stderr へ出す行は、同梱の表だけで解決する (07 §17.4 の「重ねた表を使わないもの」)。起動前・パニック時の stderr の文言 (v0.1 は `ja` のみ。英語 (ASCII) の行の併記は v0.2、OQ-67、01 §4.6): eve-host の定数表。core が出す stderr の行は `StderrLine` (キーと引数) で渡し、文言の解決は eve-host が行う (§6.3) | 07 §17 (書式・選択順・翻訳対象)、01 NFR-603 |
| 駆動 API のメソッド | eve-protocol | 02 §10.5 (正本) → 11 (使い方) |

### 12.3 正本マップ (本書が正本の概念)

全文書の正本マップは [README §4](README.md#4-正本マップ) が正で、本節では再掲しない。本書が正本の概念は、同表の「正本」列が 02 の行である (冒頭と本文で「02 が正本」と書く型・規則はこれを指す)。正本の追加・変更は先に README §4 を改める。

## 13. 主要クレート選定

> 個々のクレートの採否は、ADR で決めたもの (ropey = ADR-0004、ratatui + crossterm = ADR-0005、encoding_rs = ADR-0009、TOML = ADR-0011、thiserror / anyhow / tracing = ADR-0012、tree-sitter = ADR-0015 は確定) を除いて **提案中**。バージョンは採用確定時点の最新安定版を `Cargo.lock` で固定する。P0 スパイクと実装中の計測で起動時間・バイナリサイズ・Windows 動作を確認する。v0.1 の目標は **推移的依存 ≤ 90 (`x86_64-pc-windows-msvc`、既定 feature、normal 依存。Linux は出荷する版で加える)、C を含む依存 0、バイナリ ≤ 8 MB** (v0.6 の M40 からは、推移的依存 ≤ 110、C を含む依存は許可リストの外が 0、バイナリ ≤ 30 MB) (NFR-205 / NFR-207。いずれも Should で、v0.1 のリリースゲートは C を含む依存 0 だけ。依存数とサイズは報告する、08 §2.2)。

### 13.0 依存追加の評価基準

(1) ライセンス (Apache-2.0 と両立: MIT / Apache-2.0 / BSD / Zlib / ISC / Unicode / CC0。copyleft と非 OSI は不可、[ADR-0018](10-decisions.md#adr-0018-ライセンスと依存ライセンス方針)) (2) メンテナンス状況 (直近 1 年のリリース・メンテナ数) (3) 起動時間・バイナリサイズへの影響 (4) `unsafe` / C 依存の有無 (Windows ビルドの容易さ) (5) 推移的依存の数 (6) 代替が効くか (抽象越しに使えるか) (7) v0.1 に本当に必要か (後の版で入れられないか)。

### 13.1 テキストバッファ

| 候補 | 概要 | 長所 | 短所 / リスク | 判定 |
|---|---|---|---|---|
| **ropey** | B-tree ベースの rope | 実績 (Helix 等)、O(log n) 編集、行/char/UTF-16 インデックス、O(1) clone (スナップショット)、`Send + Sync`、チャンクイテレータ | 1.x は char インデックス中心 API (バイト正準の当方方針と変換が要る)、全文をメモリに載せる (mmap 不可)、2.x への移行動向 ([OQ-06](10-decisions.md#oq-06-ropey-のバージョン方針))。編集ごとに経路が新しく作られるため、小さな削除を Snapshot 参照で持つと未計上のメモリが残る (§14.1) | **採用 (TextStorage 抽象越し)** |
| crop | バイトインデックスの rope | バイト正準と相性が良い、高速 | 実績が ropey より少ない、UTF-16 変換は自前 | 有力な代替。TextStorage で差し替え可能に |

### 13.2 端末 / TUI

| 候補 | 長所 | 短所 / リスク | 判定 |
|---|---|---|---|
| **ratatui + crossterm** | 事実上の標準、Windows/macOS/Linux 対応、セル差分描画、全角セル対応、活発 | ratatui のウィジェットは即時モードで当方の Frame とは別概念 (変換層が必要。むしろ好都合)、crossterm の拡張キー/IME 周りの OS 差 | **採用**。ratatui は Buffer/差分描画中心に使い、ウィジェットは使わない (Buffer への書込と差分出力のみ。ADR-0005 / ADR-0044、04 §3.7)。crossterm の役割は、Windows では出力 (端末の初期化・復元とバックエンド) のみで、入力は自前の `ReadConsoleInputW` ループ (S-07)、Unix では入出力 |
| crossterm 単体 + 自前差分描画 | 依存最小、完全制御 | 差分描画・幅処理を自作 | 代替。ratatui が障害になった場合 (S-06 不合格) の退路 |

- **版の固定方針**: ratatui / crossterm の採用版は **S-06 の時点で固定** し (`Cargo.toml` では `=0.y` の範囲、`Cargo.lock` で確定)、更新は依存追加チェックリスト (§13.0) を通して行う。ratatui は 0.30 で crate が分割された (ratatui-core 等) ため、版によって API と推移的依存の数が変わる (2026-10 の最新は ratatui 0.30.2 / crossterm 0.29.0)。NFR-207 の依存数の見積もり (05 §17.2) は採用版で取り直す。unicode-width も版によって幅表が変わるので採用版を固定し、幅のテストの期待値を版と結びつける (03 §13)。

### 13.3 Unicode

| 候補 | 用途 | 長所 | リスク / 対策 | 判定 |
|---|---|---|---|---|
| **unicode-segmentation** | 書記素境界 (UAX #29) | 軽量・標準的 | 単語移動には使わない案 (文字種の遷移規則に一本化、OQ-117) | **採用 (書記素)** |
| **unicode-width** | 表示幅 (UAX #11) | 標準的 | 端末ごとに絵文字・曖昧幅・新しい Unicode の幅が異なる → 曖昧幅の設定 (NFR-605)、幅不一致時の再描画戦略を 04 で定義。長大行は char 近似モード (§14) | **採用** |
| icu4x (segmenter) | 辞書ベースの CJK 単語分割 | 高精度 | データサイズが大きい・起動コスト | 将来オプション |

### 13.4 文字コード

`eve-encoding` が実装する (§4.1)。

| 候補 | 長所 | リスク / 対策 | 判定 |
|---|---|---|---|
| **encoding_rs** | WHATWG 準拠、高速 (Firefox)、Shift_JIS/EUC-JP/ISO-2022-JP 等 | (1) UTF-16 への **エンコード** は非対応 → 自前。(2) **エンコーダは表現不能文字を常にエラーにするわけではない** (下記)。(3) EUC-JP の JIS X 0212 (補助漢字) と Shift_JIS (CP932) の外字 (0xF040〜0xF9FC → U+E000〜U+E757) は **復号専用** でエンコードできない。外字は `eve-encoding` が復号の式の逆で自前に符号化して往復させる (確定 (ユーザー回答)、OQ-206、03 §8.7 の「CP932 の外字」)。JIS X 0212 は区分 B のまま | **採用** (ただし単独では保存の安全を保証できないため、下記の照合と保持方式を併用) |
| **chardetng** | 文字コード推定 (Firefox 由来、日本語レガシー対応)。1.0 で `Iso2022JpDetection` 等の API | 推定は確率的 → BOM・UTF-8 妥当性を優先し、推定は最後。07 の `detection_candidates` は推定結果の事後フィルタ | **採用** |

**レガシー文字コード保存の方式 (ADR-0026、確定)**: WHATWG の Shift_JIS / EUC-JP エンコーダは `¥` (U+00A5) を 0x5C、`‾` (U+203E) を 0x7E、`−` (U+2212) を全角マイナス相当に **黙って写像** し、ISO-2022-JP エンコーダは半角カナを全角カナに **黙って変換** する。これらは `Unmappable` を返さないため、「Unmappable が返れば警告」だけでは FR-112 (黙って置換しない) と P1 を満たせない。そこで encoding_rs だけに頼らず次の段で守る。

| 段 | 版 | 方式 | 効果 |
|---|---|---|---|
| (1) 保存時照合 | **v0.1** | UTF-8 以外で保存するときは、**チャンクごとに encode → decode して元テキストと照合** する。一致しない文字は `Unmappable` と同じ扱い (書込前に中止し、位置一覧と選択肢: UTF-8 で保存・置換して保存 (ISO-2022-JP の半角カナは全角カナ、互換文字 (WAVE DASH 等) は CP932 の文字、それ以外は `?`。置換前に対象の一覧を示す)・中止。正本は 03 §8.6 E3) にする。**サイズ閾値は設けない** (encode とほぼ同コスト、ストリーミングでメモリは増えない) | 黙示置換を 100% 検出 (P0 S-01 で全組を実測) |
| (2a) 区分 B の検出 | **v0.1** | 読込時に再エンコードして元のバイト列と比べ、不一致 (復号専用の文字: EUC-JP の JIS X 0212 (CP932 の外字は自前の逆算で往復するので数えない、03 §8.7)、CP932 の重複符号化の非代表側、ISO-2022-JP のエスケープ選択) の **件数と最初の 100 箇所の位置** を `TextFormat.roundtrip` に記録する (メモリは定数。ISO-2022-JP は文字単位の対応付けが一意でないので **行単位** で数える、03 §8.7)。元の文字コードで保存するとき件数が 1 以上なら「N 箇所が同じ文字の別のバイト表現で保存されます (例: IBM 拡張の ¬ 0xFA54 → 0x81CA)」と確認する。未編集の上書き保存は書き込まない (§9.3) ので、確認が出るのは編集した場合だけ (v0.1〜v0.3。v0.4 の確認は (2b) の「保持なし」等の文書だけ、03 §8.6 E2') | 意味 (文字列) は変わらず、利用者の同意を得てから書く。黙って変わることはない |
| (2b) 保持方式 | v0.4 | 読込時に「復号して再び符号化すると元とは別のバイト列になる箇所」(重複符号化・復号専用の文字・ISO-2022-JP のエスケープの選び方の差と、半角カナを含む行) の元のバイト列を記録し (`PreservedMap`。Shift_JIS / EUC-JP は文字の範囲、ISO-2022-JP は ASCII 状態で始まり ASCII 状態で終わる行の内容)、保存時にその記録が **編集されていなければ、(1) の照合の結果に依らず元のバイト列をそのまま書く**。書く前に、記録ごとの照合と、出力全体を復号した照合の二重の確認をする。記録が件数 100 万または元のバイト列の合計 16 MiB を超えたら、記録を全部捨てて「保持なし」にし、元の文字コードで書くときに確認する (安全側)。細目は 03 §8.6 E2 / §8.7.1 | 補助漢字・重複符号化を含む文書を編集しても、編集していない範囲はバイト一致 (NFR-303 の区分 B / D) |

- 往復保証の区分は「保証 / 保持方式で保証 (v0.4) / 編集箇所のみ非保証 / 保存不能」の 4 つ (詳細表は 03 §8.7)。v0.1〜v0.3 の区分 B は「検出して確認」。v0.4 の区分 B / D は保持方式で編集していない範囲が一致し、確認は「保持なし」等の文書だけ (03 §8.7.1)。
- **ISO-2022-JP は v0.1 で読み書きする** (確定 (ユーザー回答)、OQ-03)。状態付き符号化 (エスケープシーケンスで文字集合を切り替える) なので、保存は次の規則に従う (アルゴリズム詳細は 03 §8)。
  - **状態の引継ぎと行ごとの終端** (確定 (ユーザー回答)、OQ-162): **行ごとにエンコーダを閉じる**。各行は `last = true` で符号化して ASCII 状態で終えてから改行バイトを付ける。1 行の内部のチャンク境界では、エンコーダ・照合用デコーダを作り直さずに状態 (ASCII / JIS X 0201 ローマ字 / JIS X 0208) を引き継ぐ。したがってファイルも必ず ASCII 状態 (`ESC ( B`) で終わる。(1) の照合も同じ単位のデコーダで行う。
  - **行末の状態 (事実)**: WHATWG / encoding_rs のエンコーダは、**JIS X 0208 状態** からは ASCII の文字 (LF・CR を含む) の前で `ESC ( B` を出して ASCII 状態に戻る。しかし **ローマ字状態** (`¥` / `‾` を `ESC ( J` で出した後) では、U+005C / U+007E 以外の ASCII を状態を変えずに出力する (改行に固有の規則は無い)。したがって `¥` を含む行の改行はローマ字状態のまま出力され、「各行が ASCII 状態から始まる」とは限らない (例: `"¥\nabc"` → `ESC ( J 5C 0A 61 62 63 ESC ( B`)。このため **行ごとにエンコーダを閉じて各行を ASCII 状態で終える** (確定 (ユーザー回答)、[OQ-162](10-decisions.md#oq-162-iso-2022-jp-保存時の行末の状態と-s-01-不合格時の退路)。FR-109 AC-3 の「各行末の前で ASCII 状態」を満たす。`"¥\nabc"` → `ESC ( J 5C ESC ( B 0A 61 62 63`)。S-01 (a') でエンコーダの実際のバイト列と、この方式の出力・照合の両立を確認する。
  - **半角カナ** (U+FF61〜FF9F): WHATWG のエンコーダは全角カナに黙って変換する → (1) の照合で不一致になり、表現不能と同じく **書込前に中止** する (v0.4 は、編集していない、ASCII 状態で始まり終わる行の半角カナを (2b) で元のバイト列のまま書く。編集した行は従来どおり)。選択肢は他の表現不能と同じ E3 の選択肢 (03 §8.6) で、別の選択肢は足さない。その「置換して保存」は、ISO-2022-JP で保存するときの半角カナを **全角カナ** に、互換文字 (下の「CP932 互換文字」) を CP932 の文字に、それ以外の表現不能文字を `?` に置き換える 1 つの Transaction (`Origin::System`、Undo 可) で、置き換える前に対象の一覧 (位置・元の文字・置換後) を示す (利用者が明示的に選んだ場合だけ置き換える。置換の ChangeSet は `JobKind::ReplaceUnmappable` (§9.3) が全文の照合から作る)。`¥` (U+00A5) と `‾` (U+203E) は JIS X 0201 ローマ字 (`ESC ( J`) で表現され、照合で一致する (S-01 で確認)。
  - **エスケープの選び方 (区分 D、03 §8.7)**: 元のファイルが `ESC $ @` (旧 JIS)、`ESC ( J` で書かれた ASCII、冗長なエスケープ、`ESC ( I` の半角カナ等を使っていると、再エンコードでバイト列が変わる。(2a) と同じく読込時に再エンコードして差の件数を記録し、編集後に ISO-2022-JP で保存するとき確認する (v0.1〜v0.3)。無編集の上書き保存は書き込まない (§9.3) のでバイト一致。v0.4 は (2b) で、ASCII 状態で始まり終わる、編集していない行を元のバイト列で書く (確認は「保持なし」等の文書だけ)。
  - **判定条件**: BOM・UTF-16 パターンの次に、「0x80 以上のバイトを含まない」「`ESC $ @` / `ESC $ B` / `ESC ( I` のいずれかを含む」「全体が Malformed なしでデコードできる」をすべて満たす場合だけ ISO-2022-JP とする。`ESC [` 等の ANSI エスケープを含むログを ISO-2022-JP と誤判定しない (判定順序の詳細は 03 §8.2)。
  - 不正バイトを含む ISO-2022-JP は読み取り専用 (エスケープ編集をしない、NFR-304)。WHATWG のデコーダは JIS X 0208 状態の CR / LF も不正バイトとする (行末で ASCII に戻さないファイルでは改行が消える)。不正バイトは他の文字コードと同じ PUA エスケープで保持・表示し、その文書は ISO-2022-JP では保存しない (名前を付けて保存・文字コードを指定して保存を含む。保存の連鎖の開始時、保存ジョブを投入する前に `msg.save.encoding_unsupported_iso2022` (04 §15.2) を示して拒否する)。他の文字コードへの保存ではエスケープ文字を表現不能として扱う (E3 / E4) (確定 (ユーザー回答)、OQ-207。03 §8.3)。
  - **S-01 不合格時** (確定 (ユーザー回答)、OQ-162): 照合が成り立たない文字コードは v0.1 では読込のみとし (別の文字コードでの保存は可。リリースノートに記載)、v0.1 のリリースは止めない。ただし Shift_JIS / EUC-JP の照合が成り立たなければ v0.1 のリリースを止める。
- UTF-16 は優先度を変えない (BOM 付き UTF-16LE/BE の読み書きを v0.1 Must に維持)。BOM なし UTF-16 は、バイナリ判定より前に NUL の配置パターンで判定する (判定順序と閾値の正本は 03 §8.2、FR-115)。判定できない・誤判定した場合は FR-111 の明示指定で回復する。
- CP932 互換文字: encoding_rs の Shift_JIS / EUC-JP の復号は Windows と同じく 0x8160 を U+FF5E (FULLWIDTH TILDE) に写し、往復する。JIS 系・Mac 系の写像の文字 (WAVE DASH U+301C・U+2016・U+00A2・U+00A3・U+00AC・U+2014 等) は UTF-8 の文書や貼り付けから入り、Shift_JIS / EUC-JP / ISO-2022-JP では `Unmappable` (U+2212 は黙示写像) になる。保存時は (1) の照合で表現不能として扱い、E3 の「置換して保存」では CP932 の文字 (U+301C → U+FF5E 等。対応表の正本は 03 §8.6 の「互換文字の表」) へ置き換える (確定 (ユーザー回答)、OQ-208。件数は `ReplaceCounts.compat`)。`¥` (U+00A5) / `‾` (U+203E) は Shift_JIS / EUC-JP では 0x5C / 0x7E に黙示写像されるので E3 の対象として利用者に知らせ、置き換えるなら U+FFE5 / U+FFE3 にする (0x5C には置き換えない)。保存データは黙って変えない (P1)。検索での同一視は、オプション `search.cp932_compat_fold` (既定 ON、v0.4。OQ-41、確定 (ユーザー回答、2026-11-11)) で行う。同一視の組は、互換文字の表から `¥` / `‾` の 2 行を除いた 8 組とする (`¥` / `‾` の多くは JIS X 0201 のローマ字から来る半角の字で、全角と半角を同一視しない原則 (03 §12.4) に合わせる。保存の E3 の表は変えない。03 §12.4.1、OQ-218 の 8。確定 (ユーザー回答、2026-11-12))。

### 13.5 検索

| 候補 | 長所 | リスク | 判定 |
|---|---|---|---|
| **regex** | 線形時間保証 (ReDoS なし)、高速 | 後方参照・先読みなし | **採用**。v0.1 は大文字小文字を区別しないリテラル検索の内部経路だけで使い、利用者が書く正規表現の検索は v0.2 (01 FR-402、03 §12.3)。feature は `std`・`unicode`・`perf` (v0.4 の M21 から `perf` の全部。それまでは `perf-inline`・`perf-literal` だけで、遅延 DFA などの実行部分が無く、文字クラスで始まるパターンが 10 倍以上遅かった。クレートは増えず、実行ファイルが約 0.2 MB 増える)。**v0.4 の M24 から `regex-syntax` も eve-core の直接の依存にする** (検索語の AST の書き換えと、一致がまたぐ行の数の上限・最大の長さの計算。03 §12.3.1。`regex` の依存として既に入っている crate で、crate の数は増やさない)。指定は `regex-syntax = { version = "0.8.11", default-features = false, features = ["std", "unicode"] }` とし、`regex` の feature (`std`・`unicode`) とそろえる。`regex` と `regex-syntax` は一緒に上げる。`regex-syntax` は 1 つの版だけを許し、版が重複したら `cargo xtask check-deps` を失敗にする (M24 の (1) で足した。`Cargo.lock` の解決 (dev 依存を含む) の中の版の数を数える。08 §2.5)。**M24 の (5) から `regex-automata` も eve-core の直接の依存にする** (すべて置換と検索バーの印で、CP932 互換文字の同一視で当たった一致を見分ける。同一視を切った検索語を、文書の前後の文脈のまま、一致の始端に固定し範囲を一致に限って PikeVM で探す。`regex` の API にはこの口が無い。03 §12.4.1)。`regex` の依存として既に入っている crate で、crate の数は増やさない。feature は `regex` が既に有効にしているもの (`std`・`syntax`・`nfa-pikevm`・`unicode`) だけにする |
| **memchr (memmem)** | リテラル検索で 1 GB/s 超 | — | **採用** (リテラル検索、チャンク境界は重なり分だけ連結して走査) |
| regex-cursor | rope のチャンクを跨いで regex を実行 (全文の連結不要) | 小規模プロジェクト (0.1.x、regex-automata 内部 API に密結合、リリースが止まっている)。キャプチャ・CRLF モードの対応が未確認。rope 対応 (`ropey` feature) は **ropey ^1.6.1 にだけ** 対応する (0.1.5 時点) ので、S-02 で ropey 1.x 以外を選んだ場合は `Cursor` を自前で実装する必要がある | **不採用** (OQ-60、S-04 の実測で 2026-11-11 に確定)。0.1.5 は、前段のリテラルの絞り込みがチャンクの境目の近くで一致を取りこぼす・短く切る (差分 fuzz で不一致。絞り込みを切ると無くなるが、10 MB の 1 行で全文連結の 3.8〜3.9 倍かかる)。リリースは 2025-02 から止まっている。複数行の正規表現 (v0.4) は、crate の数を増やさずに **行の窓の方式** で実行する (03 §12.3)。検索語の書き換えと一致がまたぐ行の数の上限の計算には、`regex` の依存の `regex-syntax` を eve-core から直接使う (crate の数は増えない。03 §12.3.1)。v0.3 までの正規表現は **行単位の実行** (1 行ずつ切り出して実行) で、`\n` を含むパターンは「未対応」と表示する |
| ignore + grep-searcher (ripgrep 部品) | ワークスペース横断検索・.gitignore | `std::fs` を直接呼ぶので FileSystem Port と `MemFs` の試験を通らない。`ignore::WalkParallel` は自前でスレッドを作る (ADR-0006 の固定 2 本・R11 に反する)。`grep-searcher` は UTF-8 と BOM 付き UTF-16 だけを扱い、Shift_JIS / EUC-JP のファイルで当たらない | **不採用** (v0.5 の計画、2026-11-20。v0.5-plan §1.2・WS-01 / WS-02)。走査は `FileSystem::read_dir` と `bg` のジョブ、gitignore の照合は eve-core の純粋関数 (06 X10)、照合はファイルごとに eve-encoding で復号して eve-core の照合器で探す (03 §12.7)。照合の正しさ・速さが git との差分試験と BM で足りなければ、§13.0 の手順で `ignore` (の照合の部分) を評価し直す |
| nucleo | ファジーマッチ (Helix) | MPL-2.0 で許可リスト (05 §17.1) に無く、rayon と parking_lot を連れてくる (未確認) | **不採用** (v0.5 の計画、2026-11-20。v0.5-plan §1.2)。ファインダ (FR-125) の照合は自作する: パレットの採点の規則 (07 §11.4) をパス用に詰めた形で作り直し、`bg` のジョブで照らし、新しい入力で前のジョブを取り消し、上位 N 件だけを返す (メインスレッドで照らすと 10 万件で NFR-103 を割る恐れがある) |

### 13.6 並行処理

| 候補 | 長所 | 短所 | 判定 |
|---|---|---|---|
| **std::thread + std::sync::mpsc** | 依存ゼロ、起動コストなし、決定的で追跡しやすい | select がない (→ 受信口 1 本の設計で不要化) | **採用 (core/host、固定 2 ワーカーと、v0.6 から構文のレーン 1 本)** |
| crossbeam-channel | select、高速 | 依存追加 | 必要になれば採用 (受信口を分けたくなった場合) |
| rayon | データ並列 (全件検索の並列化) | プールの二重化 | v0.5 で再評価し、採らない (OQ-103、2026-11-21。S-26 で自前の 8 本が `WalkParallel` より速かった) |
| **tokio** | LSP/HTTP ストリーミング/多数の IO 待ちに最適、エコシステム | ランタイムの起動・サイズ、async が core に漏れると全体が複雑化 | **採用 (eve-lsp / eve-ai の内部に限定、v1.L、feature で除外可能)** |

### 13.7 その他

| 用途 | 採用案 | 採用理由 / リスク |
|---|---|---|
| ファイル監視 (v0.5) | notify。ライセンス CC0-1.0。**debouncer の crate (`notify-debouncer-mini` / `-full`) は使わない** (定期の起床がある (未確認)。待ち合わせは core の期限で自前に行い、Host の待機がそれを待つ、05 §12.2。v0.5-plan §1.2)。**版の決め方** (M33 の仕様の PR、2026-11-22。S-24): 段 7 の PR (07 §12.6.2) の時点で 9.0.0 の安定版があればそれを使う。無ければ 9.0.0-rc を `=` で固定して入れ (8.2.2 は Windows の監視のスレッドが 100 ms ごとに起き、01 FR-117 AC-10 に反する。9.0.0-rc.9 は起きない)、安定版が出たら上げる。v0.5.0 の凍結までに rc の不具合が見つかったら 8.2.x に戻し、Windows の起床を既知の制約にする (FR-117 AC-10 を Windows では CPU 使用率だけで判定するよう、AC を先に直す)。ただし 8.2.x の Windows の backend は、イベントのあふれ (0 バイトの完了) を読み違え、`ERROR_NOTIFY_ENUM_DIR` で監視を黙って外す (Rescan を送らない。docs.rs の 8.2.0 のソースで確かめた) ので、戻すときは「1 つのディレクトリで多数の変更があると取りこぼし、監視が止まり得る」も既知の制約にし、FR-117 AC-9 の縮退の知らせが出ないことを AC に書く。段 7 の試験に、1 つのディレクトリで数千のファイルを書き換えて `Rescan` が届くことを足す (Windows と、Linux の `IN_Q_OVERFLOW`)。`default-features = false`。依存の数は S-24 で +12 (73 → 85。NFR-207 の目安 90 の内)、`links` を持つ crate は 0。**段 7 の PR (2026-11-23) の記録**: 9.0.0 の安定版 (2026-11 の時点の crates.io の最新) があったので `9.0.0` を入れた (`=` で固定しない。rust-version 1.91 で、MSRV (1.99) の内)。`cargo xtask check-deps` の推移的依存は 73 → 85 (+12、S-24 の見込みどおり)。数え方: `check-deps` は全 target の和で数える。`Cargo.lock` に足された 11 個 (notify・notify-types・walkdir・same-file・winapi-util・inotify・inotify-sys・mio・kqueue・kqueue-sys・wasi) と、前から `Cargo.lock` にあって (dev と xtask だけが使っていた) 製品から届くようになった `log` の 12 個。kqueue・kqueue-sys・wasi は BSD・WASI の target の依存で、Windows・Linux ではビルドされない。実際にビルドされる新しい crate は、Windows が notify・notify-types・walkdir・same-file・winapi-util・log の 6 個、Linux が notify・notify-types・inotify・inotify-sys・mio・walkdir・same-file・log の 8 個。**mio と無通信 (NFR-501)**: notify の Linux の backend は inotify の fd を待つのに mio (`os-poll`・`os-ext`) を使う。ソケットの型を持つ `net` の feature は有効でなく、09 §3.6 の「無通信」の扱い (`net` が有効でない mio は許す) で検査する、C を含む依存 0 (`inotify-sys` の `build.rs` は NetBSD / OpenBSD だけで libinotify をリンクし、Windows / Linux では何もしない)、`cargo deny check` は通り、重複する版は増えない。ライセンスは notify が CC0-1.0、inotify / inotify-sys が ISC、ほかは MIT か MIT との選択 (05 §17.1 の許可リストの内。`THIRD-PARTY-NOTICES.md` を作り直した) | OS ネイティブ監視。ネットワーク FS・inotify 上限・エディタ自身の保存イベント除外に注意 → 監視失敗時と、監視しない FS (`FsKind::Network`・WSL の DrvFs) は **イベント駆動 (保存前・フォーカス復帰時の metadata 比較) で代替** する。ポーリングはユーザーが明示設定した場合のみ (最小間隔 2 s、OQ-78。確定、実装は v0.6 の枠 (Could))。NFR-204 の例外として 01 に明記。C を含む依存 (`links`) を持たないことを v0.5 の M29 のスパイクで確かめる (08 §3 末尾) |
| シンタックス (v0.6) | tree-sitter ([ADR-0015](10-decisions.md#adr-0015-シンタックスハイライト方式)、確定 (ユーザー回答、2026-12-03))。文法の crate は版を固定して静的リンクし、YAML だけ 1 行を直した写し ([OQ-22](10-decisions.md#oq-22-tree-sitter-文法の同梱方式)) | インクリメンタル・構文選択 (v1.L) にも使える。リスクと扱い: C コンパイラが要る (05 §16・§18)、C のコードの中断で緊急退避が効かない (01 §4.6)、文法ごとのサイズ (第 1 段で +約 5.6 MB)、ABI 版、クエリのライセンス (12)。C を含む依存は名前の許可リストで認める (NFR-207)。syntect は採らない |
| 設定 | serde + toml (書き戻し時は toml_edit) | Rust 界隈で標準、コメント可、人間が書きやすい |
| エラー | thiserror (lib) / anyhow (bin) | 標準的・軽量 |
| ログ | tracing (マクロのみ) + 自前の最小購読者。tracing-subscriber / tracing-chrome は `bench-trace` のみ | v0.1 で必要なのは warn 以上のファイル出力だけ (ADR-0012) |
| CLI 引数 | lexopt (案) | 引数が少なく、起動時間・サイズ優先。サブコマンド増加時は clap へ ([OQ-24](10-decisions.md#oq-24-cli-引数パーサ)) |
| クリップボード | v0.1: Win32 API 直接 (windows-sys)。macOS / Linux を出荷する版: `/usr/bin/pbcopy`・`pbpaste` / OSC 52 + `/usr/bin` の `wl-copy`・`xclip`・`xsel` (OQ-111) | 外部コマンドは root しか書けないディレクトリに限って検出するので PATH 経由の偽バイナリの問題は起きない。arboard は v0.2 以降の選択肢 (S-14 で成り立たない環境があれば退路、§6.3) |
| ディレクトリ | 自前で解決する (05 §7.2) | 環境変数 (`EVE_*_DIR` → `XDG_*` → OS 既定) と既定パスの規則、macOS で XDG 形式を許すか等は 05 §7 |
| 資格情報 (v1.L) | keyring | OS キーチェーン。Linux の Secret Service 不在時は環境変数へ縮退 |
| HTTP (v1.L) | reqwest (feature `ai` では TLS なし、`ai-remote` で rustls) | SSE ストリーミング・tokio 統合・接続の drop によるキャンセル (`llama-server` は接続切断で生成を止める、06 §5.2)。ローカル LLM だけを使うビルドに TLS 依存を入れない。`unix:` エンドポイント (Unix ドメインソケット、06 §3.3 / 07 §5.12.1) が reqwest で扱えない場合は、その接続だけ hyper を直接使う (S-22 (h) で判定) |
| 推論エンジン | 使わない (外部の `llama-server` 等と HTTP で話す、ADR-0034) | エディタのプロセスに推論エンジンをリンクせず、モデルファイル (GGUF) の解析とネイティブコードのクラッシュをエディタの退避経路から切り離す (OQ-133) |
| 差分 (v1.L) | imara-diff または similar | AI 提案 (eve-ai 側)・ディスク比較 (FR-517) の差分表示。**v0.x の Reload は全置換 Transaction** とし差分ライブラリを入れない |
| Markdown (v1.L) | pulldown-cmark (eve-ai 側で構造化してから core に渡す) | core の依存を増やさない (AI チャット表示用) |
| 秘密値のゼロ化・SSE 解析 (v1.L) | zeroize/secrecy 系、SSE パーサ | v1.L の依存追加チェックリストで評価 |
| ハッシュ (外部変更検知・保存中フラグのキー) | XXH3-64 の純 Rust の実装。`eve-core` の内容ハッシュ (`ContentHash([u8; 8])`、§4.5) は `twox-hash`、`eve-platform` の保存中フラグの置き場所のキー (`hash(path)`、05 §4.6 / §7.5) は `xxhash-rust` (`eve-platform` は `eve-core` に依存できないため別の crate。同じアルゴリズムなので、どちらかにそろえるのは v0.2 の整理の候補) | C/asm 依存を v0.x に入れない (05 §17.2)。暗号学的な強度は要らない (偶然の一致を避ければ足りる) |
| C ランタイム (Windows) | 静的リンク (`+crt-static`)。`.cargo/config.toml` に `[target.x86_64-pc-windows-msvc] rustflags = ["-C", "target-feature=+crt-static"]` を書く (§17.1) | 確定 (ユーザー回答)。配布物が VC++ 再頒布可能パッケージに依存しない (単一の実行ファイルで動く) |
| JSON (駆動 API) | serde_json (dev feature `headless` のみ。v0.2 以降) | 配布同梱は OQ-120 (v0.x は同梱しない) |
| テスト | `eve_testkit::golden::check` (テキストのゴールデン。`EVE_UPDATE_GOLDEN=1` で作る・書き換える。insta は入れない、2026-11-05)、proptest、cargo-fuzz | 09 で確定 |
| アロケータ | システム既定 | C を含むアロケータは使わない。musl の malloc の性能は OQ-112 で計測 |

## 14. 性能設計の要点

| 目標 | 設計上の手段 |
|---|---|
| 起動 (NFR-101/102) | 遅延初期化 (§9.5)、起動時に作るスレッドは入力と `io` の 2 本、tokio・文法・クリップボード・ログファイルを起動経路に置かない、端末問い合わせなし、色深度は環境変数だけで判定、既定キーマップは定数表、最初の Frame を読込完了前に描画、軽量 CLI パーサ。内訳は 09 BM-101a |
| 入力遅延 (NFR-103) | メインスレッドで行うのは O(log n) 編集 + 可視範囲の Frame 生成 + 描画出力のみ。I/O (stat 含む)・全文走査・解析はジョブへ。入力の合体と Text の集約。テーマの段は事前計算 (描画時の色変換なし)。計測範囲の定義は 01 §3.0.1 |
| Frame 生成コスト | 可視行のみ。長大行は「可視列範囲に対応するバイト範囲」をチャンク単位で探索し、行全体を走査しない。行ごとのレイアウトキャッシュ (Revision で無効化、上限は可視行の 2 倍) |
| 巨大ファイル (NFR-104/105) | ropey の O(log n) 編集、チャンク読込と進捗表示、行数カウント等は遅延。閾値超で重い機能を自動無効化する枠組み (FR-123) は無効化する機能 (ハイライト) と同時に v0.6 |
| 長大行 (NFR-106) | v0.1: 閾値 (1 MiB) を超える行を含む文書は読み取り専用で開き、その行は先頭 64 KiB までレイアウトする (03 §11.5)。v0.2: 閾値超の行は **char 近似モード** (書記素 = char、幅 = char ごとの表引き、折り返し OFF) で編集でき、ASCII 連続の高速経路で 10 MB の行の各操作 p99 ≤ 100 ms (ジョブ化・キャンセル不要)。50 ms と書記素単位の正確さは v0.4 の M25 (`ColIndex` を書記素の単位に広げ、要る位置まで遅延して作り、編集では変更の位置より前を残す。ジョブにはしない。03 §14.4) |
| 検索 (NFR-108/109) | リテラルは memmem でチャンクをまたいで走査 (1 GB/s 超)。正規表現は行単位 (v0.2)。結果は 256 件 / 20 ms ごとにまとめて送る。可視範囲の同期検索は時間予算 1 ms (定数。設定キーにしない) |
| メモリ (NFR-202/203) | rope のチャンク共有、Undo は ChangeSet で保持し全文コピーをしない、Undo 上限 (文書あたり + プロセス全体 (v0.2))、デコードはストリーミング。詳細は §14.1 |
| アイドル CPU (NFR-204) | タイマはすべて deadline 方式、ポーリング禁止 |

測定手段・CI での回帰検知は 09-testing-quality。

### 14.1 メモリと安定性の規則

長時間の運用・想定外の入力で OOM・ハング・データ損失を起こさないための規則 (ADR-0031、確定)。**本節が正本**。03 は各構造の実装、09 は検査を書く。

| # | 規則 | 理由 |
|---|---|---|
| MR1 | **Undo の削除テキスト**: 64 KiB 未満の削除は `Arc<str>` にコピーする。**64 KiB 以上の削除** は記録時に Snapshot 参照 (`InsertText::Slice{snapshot, range}`) で持ち、直ちに `bg` ワーカーの **実体化ジョブ** で範囲だけを持つ独立の rope (`InsertText::Rope`) に置き換えて旧 Snapshot を解放する (範囲が文書全体なら最初から旧 rope をそのまま使う)。会計は Slice / Rope とも「削除バイト数 + 経路のオーバーヘッド見込み (8 KiB)」。詳細は 03 §6.5 | ropey 1.x の `RopeSlice` は部分木だけを所有できないので (1.6.1 では成り立たない。03 §6.5 の「実装の状態」)、Snapshot 参照は **編集前の文書全体** を保持する。その後の編集で現在の rope が経路を作り直すたびに旧 Snapshot だけが参照するノードが増え、最大で当時の文書全体 (100 MB 級) が会計外で残る。小さな削除でも Snapshot を持つと、編集ごとに新しく作られる経路 (4〜8 KiB) が解放されず、1 万ステップで 40〜80 MB が会計外に残る。実体化で会計外のメモリを「ジョブの実行中だけ」に限る |
| MR2 | **Undo の上限**: 文書あたり 64 MiB または 10,000 ステップ (いずれか一方) に加え、**プロセス全体の上限 256 MiB** (設定可。複数文書と同時に v0.2)。超えたら履歴の最も大きい文書から古い順に破棄する。直前の 1 操作は必ず保持する | 開いている文書が 20 あれば文書あたりの上限だけでは最悪 1.28 GB |
| MR3 | **受信口の生産側集約**: §9.2 の (1)〜(4) | 上限なしの受信口でメモリが際限なく増えることを防ぐ |
| MR4 | **不正バイトの多い文書**: 不正バイトの比率が 1% を超えたら、開く前に「メモリを約 N 倍使う」と警告する (512 MiB の警告と同じ確認ダイアログ)。NFR-202 は妥当なテキストに適用する | 不正バイト 1 バイトは PUA の 1 文字 (UTF-8 で 4 バイト) になり、バイナリに近いファイルではテキストが約 4 倍になる |
| MR5 | **大きな選択のコピー**: 文字列化は Host のワーカーで行い、システムクリップボードへの上限 64 MiB を設ける (§6.3) | 100 MB の全選択コピーでメインスレッドが数十 ms 止まり 100 MB を使う |
| MR6 | **利用者がサイズを決める確保は `try_reserve`** (§11.2.2) | OOM による abort の経路を減らす |
| MR7 | **データ量に比例する再帰を書かない** (§11.2.2) | スタックオーバーフローは退避されない |
| MR8 | **長時間稼働で増える構造の上限** (v0.1 から定数): メッセージ履歴 1,000 件、レイアウトキャッシュは可視行の 2 倍、検索履歴 100 件、検索結果の保持 10,000 件 / 件数カウント 1,000,000 (OQ-55)。`pending_changes` の上限は v1.L で 16 MiB (§5.3) | 8 時間の稼働 (NFR-306) で問題にしない |
| MR9 | **ワーカーとメインで Mutex を共有しない** (§9.1)。退避の経路でブロックするロックを取らない (§11.2.1) | poison とデッドロックの防止 |
| MR10 | **無編集の上書き保存は書き込まない** (§9.3、OQ-116) | レガシー文字コードの再エンコードで重複符号化のバイト列が変わることを防ぐ |
| MR11 | **状態ファイルの肥大の防止**: 退避ファイルは 30 日を超えたものを起動時に知らせ、v0.2 の復旧 UI で確認を得て削除 (§11.2.1)、クラッシュログは最新 20 件、ログはサイズでローテーション | 長く使ううちに state_dir が増え続けることを防ぐ |
| MR12 | **退避のスロット表は文書を開くときに伸ばす**: `EmergencySnapshot` のスロット表 (§11.2.1) は容量を固定せず、`ArcSwap<Arc<[Arc<ArcSwapOption<DocSnapshot>>]>>` とする。文書を開いたときに空きスロットが無ければ、メインが今のスロットを共有したまま 1 つ足した新しい表を作って差し替える (書き手はメインだけ。スロットの実体は新旧の表で共有するので、差し替えの間の更新は失われない)。打鍵ごとの更新は今の表の 1 スロットだけを差し替え、確保をしない。受信スレッドは表を 1 回読んでから各スロットを読む (ロックを取らない)。閉じた文書のスロットは空にして次に開く文書に使う。文書の数に上限を設けず、全文書を退避の対象にする | 容量を固定すると、上限を超えた文書が退避されない (MR2 が想定する 20 文書でも P1 を保つ)。表の差し替えは開く操作のときだけで、O(文書の数) |

**メモリの見積り (v0.1、100 MB の UTF-8 を 1 つ開いて少し編集した状態)**: rope 110〜140 MB + Undo 0〜64 MiB (全体の上限 256 MiB) + Frame・ratatui の 2 枚のバッファ < 2 MB + 検索結果 < 2 MB + スレッドスタック (仮想 2 MB × 3、RSS は小さい) + 実行ファイルと静的テーブル 3〜6 MB。NFR-202 (100 MB × 1.5 + 15 MB = 165 MB) に収まる見込み。

## 15. セキュリティ境界

| 入力源 | 信頼度 | 取り扱い |
|---|---|---|
| ユーザーのキー入力・コマンド | 信頼 | — |
| ユーザー設定ファイル | 信頼 (ただし誤り得る) | 検証して不正値は既定値 (FR-703) |
| ファイル内容 | **非信頼データ** | 描画前に制御文字を無害化 (NFR-503)、内容によってコマンド実行しない (モードライン無効、NFR-502)、パーサは fuzz |
| ワークスペース設定 (`.eve/` (OQ-01), `.editorconfig`) (v0.5) | 半信頼 | 「ワークスペースを信頼」するまで安全な項目 (インデント等) のみ適用。外部コマンド・LSP 起動設定は信頼後のみ (07)。**所有者が自分でない、または world-writable なディレクトリ以下のワークスペース設定・`.editorconfig` は無視して診断で通知** (確定 (ユーザー回答、2026-11-20)、OQ-35)。AI 関連項目は信頼後も適用しない (OQ-36)。v0.4 まではワークスペース設定を読まない。v0.5 は安全な項目の適用・所有者の検査・`.editorconfig` だけを入れ、準安全・危険な項目は保留して診断を出す。信頼の仕組み (記録・確認ダイアログ・`--trust`) は最初の危険な項目と一緒に入れる (07 §12 の「版」。PO の決定 2026-11-20)。v0.5 の細目 (M33 の仕様の PR、2026-11-22): 所有者の検査は置き場所のディレクトリとファイルの両方を同じハンドルで判定して読む (07 §12.1 の OWN-1〜OWN-8。所有者を判定できない FS は読まない。逃げ道はユーザー層の `workspace.safe_directories` だけ)、分類の基準と公開キーごとの分類は 07 §12.3、解析と分類は `io` のジョブの中で行う (07 §12.5)、キーの割当は `.eve/keymap.toml` で、下の層のキーの上書き・印字キー・`args` を持つ割当を使わない (07 §7.4 の WKEY-2) |
| 外部プロセス (LSP・フィルタ・プラグイン) | 非信頼 | プロセス境界、出力は検証、文書変更は Transaction 経由。**実行ファイルの探索は絶対パスの PATH 要素のみ** (cwd・相対要素・空要素を探索しない、05 §13)。ツール自体がリポジトリ内のコードを実行し得ることを信頼ダイアログで示す。クリップボード用の外部コマンドは `/usr/bin` 配下の絶対パスに限る (OQ-111) |
| 駆動 API のクライアント (`--headless`) | 半信頼 (ユーザーが明示的に起動) | 主体は External。`exec` / `net` / `edit.apply` は常に拒否、保存は `--allow-write` 明示時のみ。ネットワーク経由のトランスポートなし (§10.5) |
| AI 応答 | **非信頼** | 自動実行しない。Proposal として提示し承認後のみ適用。応答中のエスケープシーケンスも無害化 |
| ローカル LLM サーバ (v1.L) | 半信頼 (ユーザーが設定したもの) | 接続先は既定でループバック (定義の正本は 06 §11.3) のみ、LAN は設定で明示したホストだけ (06 §11.3)。同じマシンの他のプロセスやブラウザ (CORS・DNS rebinding) からもそのポートに届き得るので、管理モードは起動ごとのランダムな API キーを付け、外部サーバにも API キーの設定を勧める (06 §11.5)。サーバの応答は AI 応答と同じく非信頼 |
| ローカル LLM サーバの起動コマンドとモデルファイル (管理モード、v1.L-b) | 信頼 (ユーザー設定のみ) | 起動コマンドはユーザー設定の絶対パスだけ (ワークスペース設定からは不可)。モデルファイル (GGUF) はエディタのプロセスで解析しない (サーバ側の脆弱性はサーバのプロセスに閉じる)。サーバのツール実行機能 (`--tools` 等) を有効にする引数は付けない (06 §3.3.3) |
| ネットワーク | 非信頼 | 既定無効 (NFR-501)。設定済みエンドポイントのみ。TLS は Loopback 以外で必須、LAN は許可リストに載せた場合のみ平文可 (06 §11.3)。判定した IP に接続先を固定する (DNS rebinding 対策) |
| 貼り付け本文 | 非信頼データ | 制御文字をコマンドとして解釈しない (§7.1) |
| 一時/スワップ/ログファイル | 機密を含み得る | 所有者のみの権限 (NFR-505)、ログに本文を書かない (NFR-504) |

## 16. frontend 境界チェックリスト

**設計レビュー (v0.1 の M2 と、UI を足す各 PR) と CI (frontend-parity ジョブ。TUI × ヘッドレス参照レンダラ。ジョブは後の版で作る、§8.4)** で、以下が満たされていることを確認する。

- [ ] core / text / encoding / view / config / host が端末クレートに依存していない (R1)
- [ ] core の公開 API に ANSI エスケープ・端末固有キー表記・端末色名が現れない
- [ ] すべての UI 操作が CommandId で呼べる (パレット・キーマップから呼べる)
- [ ] キーマップ解決が core にある
- [ ] クリップボード・終了・ベルなどが Effect 経由 (端末タイトルは `Frame.title`、§6.3)
- [ ] オーバーレイ・パネルが意味的モデルで、TUI 固有のボックス描画文字を core が出していない
- [ ] Frame が Window 単位で生成でき、core はセル単位だけを扱う
- [ ] 入力の宛先 Window が `handle_input(window, ev)` で渡る
- [ ] マウス座標が「ヒット対象」として渡る
- [ ] 時間は Clock Port 経由
- [ ] frontend の差は `Capabilities` (§7.1) だけで core に伝わる。core に「TUI なら」の分岐がない
- [ ] 既定キーマップが主修飾 `mod` で書かれている (§7.2 K6)
- [ ] 境界型の変更が §8.4 の段階と手続きに従い、`CHANGELOG.md` に `eve-view:` の 1 行がある (`CONTRACT_VERSION` は C3 まで 0)
- [ ] 意味的 UI モデルの新しい変種に TUI とヘッドレス参照レンダラの描画 (または既定描画) がある
- [ ] 公開 crate に frontend 別の分岐がない (ADR-0038)

## 17. AI 連携に適した開発構成

ADR-0033 (確定) に従い、仕様・コード・テストを機械的に結び、AI コーディングエージェントと人間がヘッドレスで検証しながら並行作業できる構成にする。本節は **構造** を定め、運用の詳細 (CLAUDE.md の中身、タスクテンプレート、PR の形、CI の車線、割当表の書き方) は **11-dev-workflow** に置く。

### 17.1 リポジトリ構成 (案)

```
evoeditor/                    # 公開リポジトリ (案、12 §3.3)
├─ LICENSE / NOTICE          # Apache-2.0 単独 (確定、OQ-19 / 152。LICENSE は既存、NOTICE は 12 §3.2)
├─ CLAUDE.md / AGENTS.md     # エージェント向けの短い入口 (11-dev-workflow を参照。仕様の再掲はしない。初版は手書きの CLAUDE.md、AGENTS.md は v0.2 まで、OQ-148。M0c の内容の正本は 08 §4)
├─ CONTRIBUTING.md           # 人間向け。寄稿ポリシー (DCO。確定 (ユーザー回答)、OQ-154)。最小の版は最初の push の前に置いた (12 §5.6、2026-10-20)
├─ README.md / SECURITY.md   # 開発の状態と報告窓口 (12 §5.5 / §5.6。最初の push の前に置いた、2026-10-20)
├─ minisign.pub              # リリース署名の公開鍵 (最初の push に含めた。12 §5.6、11 §9.7)
├─ .github/                  # Issue / PR のテンプレート (最初の push の前に置いた)、ワークフロー (M1 のタスク (0) から、09 §6)
│  ├─ dependabot.yml         # 依存の更新 (cargo と GitHub Actions、週 1・グループ化。最初の push の準備で置いた、09 §6.3)
│  ├─ allowed_signers        # リリースのタグの SSH 署名の公開鍵 (git verify-tag 用、11 §9.7)
│  └─ fuzz-recipients.txt    # fuzz のクラッシュ入力を暗号化する age の受取人の公開鍵 (最初の push に含めた、09 §6.3、11 §9.7)
├─ .claude/                  # 設定・役割別エージェント・コマンド (内容は 11)
├─ CHANGELOG.md              # 版ごとの変更 (リリースノートの元。12)
├─ Cargo.toml                # workspace。[workspace.lints] に clippy 規則
├─ .cargo/config.toml        # `cargo xtask` のエイリアス ([alias] xtask = "run --package xtask --")、Windows の CRT の静的リンク
│                            # ([target.x86_64-pc-windows-msvc] rustflags = ["-C", "target-feature=+crt-static"]、§13.7)
├─ rustfmt.toml / clippy.toml # 整形と lint の設定 (clippy.toml は disallowed_methods / disallowed_types、§4.3 R3 / R7)
├─ deny.toml                 # cargo-deny (ライセンス・禁止依存・脆弱性、R6)。M1 のタスク (0) で 05 §17.1 の許可リストの deny.toml を作る (ADR-0018 は確定。暫定ではない)
├─ deps-policy.toml          # 依存規則 R1〜R11 の入力 (xtask check-deps が読む、09 §7)。R12 は deps-policy.toml を使わず、xtask check-deps が参照を探して検査する
├─ .config/nextest.toml      # cargo-nextest の設定 (09)
├─ crates/
│  ├─ eve-text/  eve-encoding/  eve-view/  eve-config/  eve-core/
│  ├─ eve-platform/  eve-host/  eve-tui/
│  ├─ eve-protocol/ (v0.2 以降)  eve-testkit/ (公開。benches/ に 09 のベンチ)
│  ├─ eve-docs-tables/        # docs の表を読む lib (publish = false。xtask、eve-tui と eve-core の dev 依存、§4.1)
│  ├─ eve-test-helpers/       # テスト用の補助プロセスの bin (save・rescue・console-event・clip-delay。publish = false、feature なし。test-hooks のビルドのテストだけが使う、§4.1)
│  ├─ eve-syntax/ (v0.6)  eve-lsp/ (v1.L)  eve-ai/ (v1.L)  # 後の版。その版で作る (§4.1)
│  └─ <crate>/tests/         # v0.1 のヘッドレス統合テスト (Rust の Harness) は各 crate の tests/ に置く
├─ bins/  evoeditor/
├─ xtask/                    # bin、publish = false (§4.1)。Windows / Linux の両方でビルドする (§4.7)。サブコマンドの正本は 11 §1。
│                            # v0.1: check, check-deps, check-themes, i18n, gen-corpus, gen-reference (v0.3 に送った), nightly, bench。
│                            # v0.2: spec-index (生成), trace, scenario run / scenario check, screenshot, check-docs, check-assets (同梱資産の台帳。最初の同梱資産と同時)。
│                            # v0.5: gen-locales (同梱の言語の表の生成と --check、07 §17.1)。
│                            # v1.L: ai-mock / ai-record
├─ fuzz/                     # cargo-fuzz の独立したワークスペース (本体の workspace に含めない。夜間 CI、09)
├─ tests/scenarios/          # シナリオ DSL (TOML、v0.2) の置き場所。v0.1 は使わない (v0.1 のテストは各 crate の tests/)
├─ tests/ac-checklist.toml   # v0.1 の AC ID → 検証するテスト・手動手順の対応表 (手書き。`xtask trace` (v0.2) までの代用、§17.2 / 09 §8.3)
├─ testdata/                 # コーパス (09 §4)
├─ spikes/<S-nn>/            # 使い捨て + REPORT.md (08 §3)
└─ docs/                     # 仕様 (正本)。spec-index.toml (v0.1 は手書きで節 ID → ファイルのみ。生成は v0.2)、traceability.md (生成、v0.2)、reference/ (生成)、ownership.toml (手書き、v0.2)、contract-changes.md (契約変更の記録、§8.4 / 11)
   └─ compat/<version>/      # 版ごとの記録 (perf / compat / acceptance の記録、09 §8.2)
      └─ release-checklist.md # リリースのチェックリスト (09 §8.2 の表を 1 行ずつ埋める。draft の Release を publish する前に埋める)
```

### 17.2 構造上の規約

| 規約 | 内容 | 正本 / 詳細 |
|---|---|---|
| crate = 作業集合 | 1 crate が 1 作業者 (人間または AI エージェント) のコンテキストに収まる粒度にする。`eve-encoding` の分離はこの理由も持つ (§4.1) | §4.1 |
| モジュール所有境界 | `eve-core` 内はモジュールごとに所有する仕様節を宣言し、`pub(crate)` の API だけを隣に見せる | §4.6 |
| 規範行 ID | 仕様の規範的な表の各行・箇条書きに安定 ID を付ける。既存の ID (K1、INV-F1、MR1、AI-INV-n、CS1、N1 …) はそのまま。無い箇所は `<文書番号>-<節>-<連番>` (例 `04-4.2-3`)。一度振ったら不変 (00 §7.1 規則 2 を規範 ID にも適用)。**v0.2 から付ける** (v0.1 は `spec:` に節 ID (例 `03 §9.3`)、`verifies:` に AC ID を書く、01 NFR-708) | 11 |
| `spec:` と `verifies:` | 実装コードの関数・モジュール・型に `/// spec: 02 §7.2 K1` (この規範を実装している)、テストに `verifies:` (この AC / 規範を検証している) を書く。v0.1 は節 ID と AC ID で書く | 11, 09 §8.3 |
| `xtask spec-index` | `docs/**/*.md` を走査して ID → `file:line` の `docs/spec-index.toml` を生成し、CI で最新性を検査する (v0.2。v0.1 は手書きの索引)。エージェントは索引で該当節だけを読む (全文を読まない) | 11 |
| `xtask trace` | `spec:` / `verifies:` が指す ID が索引に存在することの検査、現在の版の Must 要件に紐付く規範 ID で `spec:` も `verifies:` も無いものの警告。v0.1 はチェックリスト (`tests/ac-checklist.toml`) で代用し、xtask は v0.2 (記法自体は v0.1 から書く) | 09 §8.3 |
| シナリオ DSL (v0.2) | キー列・コマンド・期待状態を TOML で書く一級成果物。キー列は 07 §7.2 の設定表記、コマンドは CommandId、assert は `Query` の結果と Frame。frontend を知らない (NFR-707) | 11 (書式の正本), 09 §3.4 |
| ヘッドレス検証ループ | (1) Rust の Harness (v0.1。ASCII の Frame も出せる)、(2) `xtask scenario run --print-frame` (v0.2。ASCII の Frame = LLM 向けのスクリーンショット)、(3) 駆動 API `evoeditor --headless --rpc stdio --fake-ports` (対話的な探索。v0.2 以降、ADR-0039)。エージェントは「開く → キー → Frame を見る → 直す」を自分で回せる | §10.5, 11 |
| 決定性 | テストは偽 Port・`ManualClock`・`ManualJobSpawner` (`run_jobs()` で明示的に進める) で決定的に動く。環境 (`EVE_CONFIG_DIR`・`TZ`・`LANG`・乱数の種) を固定し、Frame JSON から時刻・絶対パスを除く | 09 |
| 契約の保護 | 境界型の変更は契約変更要求として起票し、エージェントは `eve-view` を frontend の PR で変更しない (§8.4、R9) | §8.4, 11 |
| 仕様の変更規律 | 実装中に仕様と異なる判断が要ったら、エージェントは docs を直接直さず、OQ の起票案を PR に添える。人間が 10 に取り込む | 11 |
