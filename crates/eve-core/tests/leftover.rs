//! 置換途中の痕跡の起動時の走査 (docs/05 §4.6「起動時の提案の規則」、03 §10.3 手順 1b)。
//! `MemFs` に保存中フラグと痕跡のファイルを積み、起動時の `LeftoverScan` が作る提案を確かめる。

use eve_core::{
    FileSystem, FileTime, FsPath, InflightRecord, JobResult, Leftover, LeftoverKind, SaveMethod,
};
use eve_testkit::{Harness, Unplugged};

/// 起動していない Harness (走査は `start` で起こす)。
fn env() -> Harness {
    Harness::builder().defer_start().build()
}

/// 起動して走査の結果を受ける。
fn start(h: &mut Harness) -> Vec<Leftover> {
    h.editor.open_initial(None, false);
    h.run_jobs();
    h.editor.leftovers().to_vec()
}

/// 原子的保存の中断の記録を積む。`seq` はフラグの名前、`secs` は保存の開始時刻。
fn record(h: &Harness, method: SaveMethod, target: &str, seq: u32, secs: i64) -> InflightRecord {
    let r = make(method, target, seq, secs);
    h.fs.add_inflight(r.clone());
    r
}

fn make(method: SaveMethod, target: &str, seq: u32, secs: i64) -> InflightRecord {
    InflightRecord {
        target: FsPath::from(target),
        pid: 100,
        started_at: Some(FileTime { secs, nanos: 0 }),
        method,
        tmp: Some(FsPath::from(format!("{target}.eve-tmp-{seq}").as_str())),
        backup: Some(FsPath::from(format!("{target}.eve-bak-{seq}").as_str())),
        backup_recorded: false,
        backup_complete: false,
        flag: FsPath::from(format!("/s/inflight/{seq}.toml").as_str()),
        malformed: false,
    }
}

#[test]
fn 痕跡が無ければ提案しない() {
    let mut s = env();
    let actual = start(&mut s);
    assert!(actual.is_empty(), "{actual:?}");
}

// verifies: NFR-301
#[test]
fn t_が無く_bak_だけなら_bak_を戻す提案() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    let l = start(&mut s);
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0].kind, LeftoverKind::Bak);
    assert_eq!(l[0].target, FsPath::from("/w/a.txt"));
    assert_eq!(l[0].bak, Some(FsPath::from("/w/a.txt.eve-bak-1")));
    assert_eq!(l[0].tmp, None);
    assert_eq!(l[0].flags, vec![FsPath::from("/s/inflight/1.toml")]);
}

// verifies: NFR-301
#[test]
fn t_が無く_bak_と_tmp_の両方なら両方の提案() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    s.fs.add_file("/w/a.txt.eve-tmp-1", b"new");
    let l = start(&mut s);
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0].kind, LeftoverKind::BakAndTmp);
    assert!(l[0].bak.is_some() && l[0].tmp.is_some());
}

#[test]
fn t_が在って_bak_があれば削除漏れ_tmp_もあれば別の提案を続ける() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    s.fs.add_file("/w/a.txt", b"new");
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    let l = start(&mut s);
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].kind, LeftoverKind::StaleBak);

    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    s.fs.add_file("/w/a.txt", b"new");
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    s.fs.add_file("/w/a.txt.eve-tmp-1", b"x");
    let l = start(&mut s);
    let kinds: Vec<_> = l.iter().map(|x| x.kind).collect();
    assert_eq!(kinds, vec![LeftoverKind::StaleBak, LeftoverKind::Tmp]);
}

#[test]
fn tmp_だけなら_t_の有無に依らず_tmp_の提案() {
    for t_exists in [false, true] {
        let mut s = env();
        record(&s, SaveMethod::NewFile, "/w/n.txt", 1, 10);
        s.fs.add_file("/w/n.txt.eve-tmp-1", b"x");
        if t_exists {
            s.fs.add_file("/w/n.txt", b"y");
        }
        let l = start(&mut s);
        assert_eq!(l.len(), 1, "t_exists={t_exists}: {l:?}");
        assert_eq!(l[0].kind, LeftoverKind::Tmp);
        assert_eq!(l[0].tmp, Some(FsPath::from("/w/n.txt.eve-tmp-1")));
    }
}

#[test]
fn t_が在り痕跡が何も残っていない記録はフラグだけを消す() {
    let mut s = env();
    s.fs.add_file("/w/a.txt", b"saved");
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    let actual = start(&mut s);
    assert!(actual.is_empty(), "{actual:?}");
    assert!(s.fs.inflight_records().is_empty(), "フラグを掃除する");
}

#[test]
fn 提案したフラグは残す() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    start(&mut s);
    assert_eq!(s.fs.inflight_records().len(), 1, "片付けるまで残す");
}

#[test]
fn 直接上書きと壊れたフラグは対象にせずフラグを残す() {
    let mut s = env();
    let mut inplace = make(SaveMethod::InPlace, "/w/a.txt", 1, 10);
    inplace.backup_recorded = true;
    inplace.backup_complete = true;
    s.fs.add_inflight(inplace);
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    let mut bad = make(SaveMethod::Atomic, "", 2, 10);
    bad.malformed = true;
    s.fs.add_inflight(bad);
    let l = start(&mut s);
    assert!(l.is_empty(), "{l:?}");
    assert_eq!(s.fs.inflight_records().len(), 2, "どちらのフラグも残す");
}

#[test]
fn 複数の提案は記録の新しい順() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/old.txt", 1, 10);
    record(&s, SaveMethod::Atomic, "/w/new.txt", 2, 30);
    record(&s, SaveMethod::Atomic, "/w/mid.txt", 3, 20);
    for n in ["old", "new", "mid"] {
        let seq = match n {
            "old" => 1,
            "new" => 2,
            _ => 3,
        };
        s.fs.add_file(&format!("/w/{n}.txt.eve-bak-{seq}"), b"b");
    }
    let l = start(&mut s);
    let targets: Vec<String> = l.iter().map(|x| x.target.display()).collect();
    assert_eq!(targets, vec!["/w/new.txt", "/w/mid.txt", "/w/old.txt"]);
}

#[test]
fn 同じ_t_の記録は_1_件にまとめる() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    record(&s, SaveMethod::Atomic, "/w/a.txt", 2, 20);
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    s.fs.add_file("/w/a.txt.eve-tmp-2", b"x");
    let l = start(&mut s);
    assert_eq!(l.len(), 1, "{l:?}");
    assert_eq!(l[0].kind, LeftoverKind::BakAndTmp);
    assert_eq!(l[0].flags.len(), 2);
    assert_eq!(l[0].recorded_at, Some(FileTime { secs: 20, nanos: 0 }));
}

#[test]
fn 記録の無い書込途中の事前バックアップだけを片付ける() {
    let mut s = env();
    s.fs.add_orphan_backup("/b/k-1-100.bak.tmp", true, 3);
    s.fs.add_orphan_backup("/b/k-2-100.bak", false, 3);
    // フラグが記録している事前バックアップの書込途中の写しは残す
    let mut r = make(SaveMethod::InPlace, "/w/a.txt", 1, 10);
    r.backup = Some(FsPath::from("/b/k-3-100.bak"));
    s.fs.add_inflight(r);
    s.fs.add_orphan_backup("/b/k-3-100.bak.tmp", true, 1);
    start(&mut s);
    let left: Vec<String> =
        s.fs.orphan_backup_paths()
            .iter()
            .map(FsPath::display)
            .collect();
    assert_eq!(
        left,
        vec!["/b/k-2-100.bak", "/b/k-3-100.bak.tmp"],
        "完全な写しと、記録のある写しは残す"
    );
}

// ---- 保存先のボリュームが外れているとき (05 §4.6「フラグを消す条件」、Issue #704) ----

/// 取り外せるボリューム `/mnt/x` の直下の文書の保存が途中で止まり、一時ファイルとフラグが残っている。
fn interrupted_on_volume(method: SaveMethod) -> Harness {
    let h = env();
    record(&h, method, "/mnt/x/a.txt", 1, 10);
    if method == SaveMethod::Atomic {
        h.fs.add_file("/mnt/x/a.txt", b"old");
    }
    h.fs.add_file("/mnt/x/a.txt.eve-tmp-1", b"new");
    h
}

const ALL_UNPLUGGED: [Unplugged; 3] = [
    Unplugged::NoFolder,
    Unplugged::EmptyFolder,
    Unplugged::IoError,
];

// verifies: NFR-301
#[test]
fn ボリュームが外れている間の起動ではフラグを残し_戻した後の起動で提案する() {
    for method in [SaveMethod::Atomic, SaveMethod::NewFile] {
        for how in ALL_UNPLUGGED {
            let mut s = interrupted_on_volume(method);
            s.fs.unplug("/mnt/x", how);
            let l = start(&mut s);
            assert!(l.is_empty(), "{method:?} {how:?}: {l:?}");
            assert_eq!(s.fs.inflight_records().len(), 1, "{method:?} {how:?}");
            s.fs.replug();
            let l = start(&mut s);
            assert_eq!(l.len(), 1, "{method:?} {how:?}: {l:?}");
            assert_eq!(l[0].kind, LeftoverKind::Tmp);
            assert_eq!(l[0].tmp, Some(FsPath::from("/mnt/x/a.txt.eve-tmp-1")));
        }
    }
}

// 開くときの照合も、外れている間にフラグを消さない (マウント先の空のフォルダではキーが同じになり、記録が見つかる)
#[test]
fn ボリュームが外れている間に開いてもフラグを残し_戻した後の起動で提案する() {
    for how in ALL_UNPLUGGED {
        let mut s = interrupted_on_volume(SaveMethod::Atomic);
        s.fs.unplug("/mnt/x", how);
        s.editor.open_initial(Some("/mnt/x/a.txt"), false);
        s.run_jobs();
        assert_eq!(s.fs.inflight_records().len(), 1, "{how:?}");
        s.fs.replug();
        let l = start(&mut s);
        assert_eq!(l.len(), 1, "{how:?}: {l:?}");
    }
}

// 戻したボリュームの新規ファイルの中断は、開いたときにも案内する
#[test]
fn ボリュームを戻して開くと新規ファイルの中断を案内する() {
    for how in ALL_UNPLUGGED {
        let mut s = interrupted_on_volume(SaveMethod::NewFile);
        s.fs.unplug("/mnt/x", how);
        start(&mut s);
        s.fs.replug();
        s.editor.open_initial(Some("/mnt/x/a.txt"), false);
        s.run_jobs();
        let m = s.messages();
        assert!(
            m.contains(&"msg.open.interrupted_new".to_owned()),
            "{how:?}: {m:?}"
        );
    }
}

/// 新規ファイルの第 3 の退路の中断 (空の T と中身のある一時ファイル。05 §4.1、Issue #635) が `/mnt/x` の直下に残っている。
fn interrupted_over_empty() -> Harness {
    let h = interrupted_on_volume(SaveMethod::NewFile);
    h.fs.add_file("/mnt/x/a.txt", b"");
    h
}

// 空の T と一時ファイルの組も、外れている間の起動・開くときに失わず、戻した後の提案と開くときの案内が両方出る
// verifies: NFR-301
#[test]
fn 空の_t_と一時ファイルが残ったボリュームも_戻した後に提案と案内の両方が出る() {
    for how in ALL_UNPLUGGED {
        let mut s = interrupted_over_empty();
        s.fs.unplug("/mnt/x", how);
        let l = start(&mut s);
        assert!(l.is_empty(), "{how:?}: {l:?}");
        s.editor.open_initial(Some("/mnt/x/a.txt"), false);
        s.run_jobs();
        assert_eq!(s.fs.inflight_records().len(), 1, "{how:?}");
        s.fs.replug();
        let l = start(&mut s);
        assert_eq!(l.len(), 1, "{how:?}: {l:?}");
        assert_eq!(
            (l[0].kind, l[0].target_empty),
            (LeftoverKind::Tmp, true),
            "{how:?}"
        );
        let mut s = interrupted_over_empty();
        s.fs.unplug("/mnt/x", how);
        start(&mut s);
        s.fs.replug();
        s.editor.open_initial(Some("/mnt/x/a.txt"), false);
        s.run_jobs();
        let m = s.messages();
        assert!(
            m.contains(&"msg.open.interrupted_new_empty".to_owned()),
            "{how:?}: {m:?}"
        );
        assert_eq!(s.fs.inflight_records().len(), 1, "報告した記録は残す");
    }
}

// 空の T だけが在って一時ファイルが確かに無ければ、フォルダの中身は見えているのでフラグを片付ける
#[test]
fn 空の_t_だけが残った記録は片付ける() {
    let mut s = interrupted_over_empty();
    s.fs.remove(&FsPath::from("/mnt/x/a.txt.eve-tmp-1"));
    let l = start(&mut s);
    assert!(l.is_empty(), "{l:?}");
    assert_eq!(s.fs.inflight_records(), []);
}

// 外れたままのボリューム・消された文書の記録が溜まり続けない: 上限 (64 件) を超えた分は古いものから消す
#[test]
fn 分からない記録のフラグは上限まで残し古いものから消す() {
    let mut s = env();
    for i in 1..=67_u32 {
        record(
            &s,
            SaveMethod::Atomic,
            &format!("/gone/{i}.txt"),
            i,
            i64::from(i),
        );
    }
    // 提案のあるフラグは上限に数えず、消さない
    record(&s, SaveMethod::Atomic, "/w/a.txt", 100, 0);
    s.fs.add_file("/w/a.txt.eve-bak-100", b"old");
    let l = start(&mut s);
    assert_eq!(l.len(), 1, "{l:?}");
    let left = s.fs.inflight_records();
    assert_eq!(left.len(), 64 + 1);
    let oldest = left.iter().filter_map(|r| r.started_at).map(|t| t.secs);
    assert_eq!(
        oldest.filter(|s| *s > 0).min(),
        Some(4),
        "古い 3 件だけを消す"
    );
}

// 同じ T の別の痕跡が見えれば、フォルダの中身は見えている。痕跡の無い記録のフラグは消してよい
#[test]
fn 同じ_t_の別の痕跡が在れば痕跡の無い記録のフラグを消す() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    record(&s, SaveMethod::Atomic, "/w/a.txt", 2, 20);
    s.fs.add_file("/w/a.txt.eve-bak-2", b"old");
    let l = start(&mut s);
    assert_eq!(l.len(), 1, "{l:?}");
    let left = s.fs.inflight_records();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].flag, FsPath::from("/s/inflight/2.toml"));
}

// 同じ T に一時ファイルが 2 つ残っているとき、1 つ目を消してもう 1 つのフラグまで消さない
#[test]
fn 片付けた後も別の記録の一時ファイルが残っていればそのフラグを残す() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    record(&s, SaveMethod::Atomic, "/w/a.txt", 2, 20);
    s.fs.add_file("/w/a.txt", b"old");
    s.fs.add_file("/w/a.txt.eve-tmp-1", b"x");
    s.fs.add_file("/w/a.txt.eve-tmp-2", b"y");
    start(&mut s);
    s.advance_ms(0);
    assert_eq!(s.overlay(), "dialog");
    s.answer(1); // 一時ファイルを削除
    s.run_jobs();
    assert!(!s.fs.exists("/w/a.txt.eve-tmp-1"));
    let left = s.fs.inflight_records();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].flag, FsPath::from("/s/inflight/2.toml"));
    let l = start(&mut s);
    assert_eq!(l.len(), 1, "次の起動でもう 1 つを提案する: {l:?}");
}

// 退避名と一時ファイルの両方が残り T が在るとき、退避名だけを消しても一時ファイルのフラグは残す
#[test]
fn 退避名を消しても一時ファイルが残っていればフラグを残す() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    s.fs.add_file("/w/a.txt", b"new");
    s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
    s.fs.add_file("/w/a.txt.eve-tmp-1", b"x");
    start(&mut s);
    s.advance_ms(0);
    s.answer(0); // 退避名を削除
    s.run_jobs();
    assert!(!s.fs.exists("/w/a.txt.eve-bak-1"));
    assert_eq!(s.fs.inflight_records().len(), 1);
}

// 記録を列挙できないときは、どのバックアップが記録されているか分からないので片付けない
#[test]
fn フラグを列挙できなければ書込途中の事前バックアップを消さない() {
    let mut s = env();
    s.fs.add_orphan_backup("/b/k-1-100.bak.tmp", true, 3);
    s.fs.set_inflight_unreadable(true);
    start(&mut s);
    assert_eq!(s.fs.orphan_backup_paths().len(), 1);
    s.fs.set_inflight_unreadable(false);
    start(&mut s);
    let left = s.fs.orphan_backup_paths();
    assert!(left.is_empty(), "{left:?}");
}

// ---- 区切って譲る (05 §4.6「フラグを消すのは『確かに無い』と分かるときだけ」の 5、Issue #704) ----

/// 起動し、走査のはじめの区切り (記録の列挙) だけを終えた状態にする。残っているジョブは走査の続きだけ。
fn begin_scan(h: &mut Harness, open: Option<&str>) {
    h.editor.open_initial(open, false);
    while h.pending_jobs() > 1 {
        assert!(h.run_one_job());
    }
    // 走査は最後に積むので、残りの 1 つは走査。はじめの区切りを走らせる
    assert!(h.run_one_job());
    assert_eq!(h.pending_jobs(), 1, "続きが積まれている");
}

// 応答しない共有の記録があっても、次の区切りの前に保存・読込が走る
#[test]
fn 走査の区切りの間に積んだ保存が先に走る() {
    let mut s = Harness::builder()
        .defer_start()
        .file("/w/doc.txt", b"abc")
        .build();
    for i in 1..=2 {
        record(&s, SaveMethod::Atomic, &format!("/w/{i}.txt"), i, 10);
        s.fs.add_file(&format!("/w/{i}.txt.eve-bak-{i}"), b"old");
    }
    begin_scan(&mut s, Some("/w/doc.txt"));
    s.text("x");
    s.cmd("file.save");
    while s.fs.read("/w/doc.txt").as_deref() != Some(b"xabc") {
        assert!(s.run_one_job(), "保存が終わらない");
    }
    assert!(s.editor.leftovers().is_empty(), "走査はまだ途中");
    assert!(s.pending_jobs() > 0);
    s.run_jobs();
    assert_eq!(s.editor.leftovers().len(), 2);
}

// T 1 つごとに譲る: 区切りは、記録の列挙・T ごと・最後の見直し
#[test]
fn 走査は_t_1_つごとに区切る() {
    let mut s = env();
    for i in 1..=3 {
        record(&s, SaveMethod::Atomic, &format!("/w/{i}.txt"), i, 10);
    }
    begin_scan(&mut s, None);
    let mut steps = 0;
    while s.run_one_job() {
        steps += 1;
    }
    assert_eq!(steps, 3 + 1);
}

// 譲っている間に同じ名前のフラグの中身が変わったら、古い一覧を根拠に消さない
#[test]
fn 区切りの間に変わったフラグは古い一覧で消さない() {
    let mut s = env();
    s.fs.add_file("/w/a.txt", b"saved");
    let old = record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    begin_scan(&mut s, None);
    // 痕跡の無い記録が消え、同じ名前で別の記録 (一時ファイルが残っている) ができた
    s.fs.remove_file(&old.flag).unwrap();
    s.fs.add_file("/w/a.txt.eve-tmp-9", b"new");
    s.fs.add_inflight(InflightRecord {
        tmp: Some(FsPath::from("/w/a.txt.eve-tmp-9")),
        ..old
    });
    s.run_jobs();
    assert_eq!(s.fs.inflight_records().len(), 1);
}

// 譲っている間に列挙できなくなったら何も消さない
#[test]
fn 区切りの間に列挙できなくなったら消さない() {
    let mut s = env();
    s.fs.add_file("/w/a.txt", b"saved");
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    begin_scan(&mut s, None);
    s.fs.set_inflight_unreadable(true);
    s.run_jobs();
    assert_eq!(s.fs.inflight_records().len(), 1);
}

// 上限で消すときも、最後に見直して、変わった記録を消さない・数えない
#[test]
fn 上限の片付けは最後に見直した記録だけを数える() {
    let mut s = env();
    let recs: Vec<_> = (1..=66_u32)
        .map(|i| {
            let t = format!("/gone/{i}.txt");
            record(&s, SaveMethod::Atomic, &t, i, i64::from(i))
        })
        .collect();
    begin_scan(&mut s, None);
    for _ in &recs {
        assert!(s.run_one_job());
    }
    // 全部を「分からない」と数えた後に、いちばん古い記録が別の中身になり、2 番目が消えた
    s.fs.remove_file(&recs[0].flag).unwrap();
    s.fs.remove_file(&recs[1].flag).unwrap();
    s.fs.add_inflight(InflightRecord {
        pid: 101,
        ..recs[0].clone()
    });
    s.run_jobs();
    let left = s.fs.inflight_records();
    assert_eq!(left.len(), 65, "残りは 64 件ちょうどなので消さない");
    assert!(left.iter().any(|r| r.pid == 101));
}

// 譲っている間に T ができた・退避名が無くなった提案は出さない (前提が変わった。フラグは残り、次の起動でまた調べる)
#[test]
fn 区切りの間に前提が変わった提案は出さない() {
    for change in ["t", "bak", "none"] {
        let mut s = env();
        record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
        s.fs.add_file("/w/a.txt.eve-bak-1", b"old");
        begin_scan(&mut s, None);
        assert!(s.run_one_job());
        match change {
            "t" => s.fs.add_file("/w/a.txt", b"new"),
            "bak" => s.fs.remove(&FsPath::from("/w/a.txt.eve-bak-1")),
            _ => {}
        }
        s.run_jobs();
        let l = s.editor.leftovers();
        assert_eq!(l.len(), usize::from(change == "none"), "{change}: {l:?}");
        assert_eq!(s.fs.inflight_records().len(), 1, "{change}");
    }
}

// 「T が空で、一時ファイルが唯一の写しかもしれない」が変わった提案も出さない (1 行の有無が今の状態と合わない)
#[test]
fn 区切りの間に_t_が空かどうかが変わった提案は出さない() {
    for (before, after) in [("", "x"), ("x", ""), ("", ""), ("x", "y")] {
        let mut s = interrupted_on_volume(SaveMethod::NewFile);
        s.fs.add_file("/mnt/x/a.txt", before.as_bytes());
        begin_scan(&mut s, None);
        assert!(s.run_one_job());
        s.fs.add_file("/mnt/x/a.txt", after.as_bytes());
        s.run_jobs();
        let l = s.editor.leftovers();
        let same = before.is_empty() == after.is_empty();
        assert_eq!(l.len(), usize::from(same), "{before:?} {after:?}: {l:?}");
        assert!(l.iter().all(|l| l.target_empty == before.is_empty()));
        assert_eq!(s.fs.inflight_records().len(), 1);
    }
}

// 途中の取消し (終了): 続きを積まず、分からない記録を消さない
#[test]
fn 途中で取り消したら続きを走らせず何も消さない() {
    let mut s = env();
    for i in 1..=70_u32 {
        let t = format!("/gone/{i}.txt");
        record(&s, SaveMethod::Atomic, &t, i, i64::from(i));
    }
    begin_scan(&mut s, None);
    assert!(s.run_one_job());
    s.cancel_jobs();
    s.run_jobs();
    assert_eq!(s.pending_jobs(), 0);
    assert_eq!(s.editor.leftovers(), []);
    assert_eq!(s.fs.inflight_records().len(), 70);
}

// 退避・スワップの案内 (RecoveryScan) を、利用者のボリュームを調べる走査より先に終える
#[test]
fn 痕跡の走査は退避の走査の後に終わる() {
    let mut s = env();
    record(&s, SaveMethod::Atomic, "/w/a.txt", 1, 10);
    s.editor.open_initial(None, false);
    let mut order = Vec::new();
    s.run_jobs_with(|o| match &o.body {
        JobResult::RecoveryFound { .. } => order.push("recovery"),
        JobResult::LeftoversFound { .. } => order.push("leftovers"),
        _ => {}
    });
    assert_eq!(order, ["recovery", "leftovers"]);
}

// 上限で消す順は、フラグのファイルの更新時刻 (保存の時刻) が書いたプロセスの起動時刻より先
#[test]
fn 上限で消す順はフラグの更新時刻による() {
    let mut s = env();
    // 起動時刻は 1 番が最も古く、フラグの更新時刻は 1 番が最も新しい
    for i in (1..=65_u32).rev() {
        let t = format!("/gone/{i}.txt");
        let r = record(&s, SaveMethod::Atomic, &t, i, i64::from(i));
        s.fs.set_file(&r.flag, b"flag");
    }
    start(&mut s);
    let left = s.fs.inflight_records();
    assert_eq!(left.len(), 64);
    let has = |i: u32| {
        left.iter()
            .any(|r| r.target == FsPath::from(format!("/gone/{i}.txt").as_str()))
    };
    assert!(has(1) && !has(65), "更新時刻の最も古い 65 番を消す");
}

// 05 §4.6 の 3: 報告しない直接上書きの記録は、一時名が無い (`backup/` ごと無くてもよい) ときに消し、調べられなければ残す
#[test]
fn 直接上書きの記録は一時名が確かに無いときだけ消す() {
    for (how, left) in [
        (None, 0),
        (Some(Unplugged::EmptyFolder), 0),
        (Some(Unplugged::NoFolder), 0),
        (Some(Unplugged::IoError), 1),
    ] {
        let mut s = env();
        s.fs.add_file("/w/a.txt", b"old");
        s.fs.add_file("/b/other.bak", b"x");
        s.fs.add_inflight(InflightRecord {
            tmp: None,
            backup: Some(FsPath::from("/b/x.bak")),
            backup_recorded: true,
            ..make(SaveMethod::InPlace, "/w/a.txt", 1, 10)
        });
        if let Some(how) = how {
            s.fs.unplug("/b", how);
        }
        s.editor.open_initial(Some("/w/a.txt"), false);
        s.run_jobs();
        assert_eq!(s.fs.inflight_records().len(), left, "{how:?}");
    }
}
