//! Library behaviour and multi-device convergence.

use tsundoku_store::{
    Library, NewTranslation, NovelKey, OpKind, ReadingPosition, Segment, StoreError,
};

fn novel() -> NovelKey {
    NovelKey::new("syosetu", "n1")
}

fn translation(source: &tsundoku_store::BlobHash, model: &str, text: &str) -> NewTranslation {
    NewTranslation {
        novel: novel(),
        number: 1,
        source: source.clone(),
        title: format!("Title by {model}"),
        paragraphs: vec![text.to_string()],
        alignment: vec![Segment {
            source: 0..1,
            target: 0..1,
        }],
        model: model.to_string(),
        prompt_hash: "p".to_string(),
        paragraph_markers: true,
    }
}

/// Copies every op (and the blobs it needs) from `from` that `to` lacks.
fn sync(from: &Library, to: &mut Library) {
    for op in from.ops_since(from.device(), 0).unwrap() {
        for hash in op.kind.blobs() {
            let data = from.blob(hash).unwrap().unwrap();
            to.put_blob(&data).unwrap();
        }
        to.apply_remote(&op).unwrap();
    }
}

#[test]
fn novel_fields_are_set_independently_and_unchanged_values_record_nothing() {
    let mut library = Library::open_in_memory().unwrap();
    library
        .set_novel_info(
            &novel(),
            Some("無職転生"),
            None,
            Some("https://x/n1"),
            Some(false),
        )
        .unwrap();
    library
        .set_novel_info(&novel(), None, Some("Mushoku Tensei"), None, None)
        .unwrap();
    let ops_before = library.ops_since(library.device(), 0).unwrap().len();
    library
        .set_novel_info(&novel(), Some("無職転生"), None, None, Some(false))
        .unwrap();
    assert_eq!(
        library.ops_since(library.device(), 0).unwrap().len(),
        ops_before
    );

    let stored = library.novel(&novel()).unwrap().unwrap();
    assert_eq!(stored.title.as_deref(), Some("無職転生"));
    assert_eq!(stored.translated_title.as_deref(), Some("Mushoku Tensei"));
    assert_eq!(stored.source_url.as_deref(), Some("https://x/n1"));
    assert_eq!(stored.oneshot, Some(false));
    assert_eq!(library.novels().unwrap().len(), 1);
}

#[test]
fn source_revisions_dedupe_and_newest_wins() {
    let mut library = Library::open_in_memory().unwrap();
    let first = library
        .add_source_chapter(&novel(), 1, "第一話", None, "一行目\n\n三行目")
        .unwrap();
    let again = library
        .add_source_chapter(&novel(), 1, "第一話", None, "一行目\n\n三行目")
        .unwrap();
    assert_eq!(first, again);
    assert_eq!(library.ops_since(library.device(), 0).unwrap().len(), 1);

    library
        .add_source_chapter(&novel(), 1, "第一話（改）", None, "改稿\r\n二行目")
        .unwrap();
    let chapter = library.source_chapter(&novel(), 1).unwrap().unwrap();
    assert_eq!(chapter.title, "第一話（改）");
    assert_eq!(chapter.paragraphs(), vec!["改稿", "二行目"]);

    let chapters = library.chapters(&novel()).unwrap();
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].title, "第一話（改）");
    assert!(library.source_chapter(&novel(), 2).unwrap().is_none());
}

#[test]
fn newest_translation_shows_unless_another_is_preferred() {
    let mut library = Library::open_in_memory().unwrap();
    let source = library
        .add_source_chapter(&novel(), 1, "第一話", None, "本文")
        .unwrap();
    let old = library
        .add_translation(translation(&source, "old-model", "Old"))
        .unwrap();
    let new = library
        .add_translation(translation(&source, "new-model", "New"))
        .unwrap();

    let current = library.current_translation(&novel(), 1).unwrap().unwrap();
    assert_eq!(current.summary.id, new);
    assert_eq!(current.paragraphs, vec!["New"]);
    assert_eq!(current.alignment[0].source, 0..1);

    library.prefer_translation(&novel(), 1, &old).unwrap();
    let current = library.current_translation(&novel(), 1).unwrap().unwrap();
    assert_eq!(current.summary.model, "old-model");

    let all = library.translations(&novel(), 1).unwrap();
    assert_eq!(
        all.iter().map(|t| t.model.as_str()).collect::<Vec<_>>(),
        ["old-model", "new-model"]
    );
    assert_eq!(library.chapters(&novel()).unwrap()[0].translations, 2);
    assert_eq!(
        library.current_titles(&novel()).unwrap()[&1],
        "Title by old-model"
    );
}

#[test]
fn names_follow_votes_then_overrides() {
    let mut library = Library::open_in_memory().unwrap();
    let vote = |original: &str, english: &str, part: &str| {
        (original.to_string(), english.to_string(), part.to_string())
    };
    library
        .add_name_votes(
            &novel(),
            &[
                vote("太郎", "Taro", "unknown"),
                vote("太郎", "Tarou", "given"),
                vote("太郎", "Taro", "given"),
                vote("田中", "Tanaka", "family"),
                vote("花子", "Hanako", "given"),
                vote("花子", "Hanaco", "given"),
            ],
        )
        .unwrap();

    let names = library.name_mapping(&novel()).unwrap();
    assert_eq!(names["太郎"].english, "Taro");
    assert_eq!(names["太郎"].votes, 2);
    assert_eq!(names["太郎"].part, "given");
    // Ties go to the alphabetically first rendering.
    assert_eq!(names["花子"].english, "Hanaco");

    library
        .set_name(&novel(), "花子", Some("Hana"), "given")
        .unwrap();
    library.set_name(&novel(), "田中", None, "family").unwrap();
    let names = library.name_mapping(&novel()).unwrap();
    assert_eq!(names["花子"].english, "Hana");
    assert!(names["花子"].manual);
    assert!(!names.contains_key("田中"));
}

#[test]
fn coverage_and_reading_position_round_trip() {
    let mut library = Library::open_in_memory().unwrap();
    library.add_scout_coverage(&novel(), &[3, 1, 3]).unwrap();
    library.add_scout_coverage(&novel(), &[1]).unwrap();
    assert_eq!(
        library
            .scout_coverage(&novel())
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        [1, 3]
    );
    assert_eq!(library.ops_since(library.device(), 0).unwrap().len(), 1);

    let position = ReadingPosition {
        number: 4,
        paragraph: 12,
        fraction: 0.5,
    };
    library
        .set_reading_position(&novel(), position.clone())
        .unwrap();
    assert_eq!(library.reading_position(&novel()).unwrap(), Some(position));
}

#[test]
fn devices_converge_whatever_order_ops_arrive_in() {
    let mut a = Library::open_in_memory().unwrap();
    let mut b = Library::open_in_memory().unwrap();
    assert_ne!(a.device(), b.device());

    let vote = |english: &str| vec![("太郎".to_string(), english.to_string(), "given".to_string())];
    let source = a
        .add_source_chapter(&novel(), 1, "第一話", None, "本文")
        .unwrap();
    a.add_name_votes(&novel(), &vote("Taro")).unwrap();
    a.set_novel_info(&novel(), Some("題"), Some("Title A"), None, None)
        .unwrap();
    a.add_translation(translation(&source, "a-model", "A"))
        .unwrap();

    // B sees A's changes before making its own, so B's title is causally later.
    sync(&a, &mut b);
    b.add_name_votes(&novel(), &vote("Tarou")).unwrap();
    b.add_name_votes(&novel(), &vote("Tarou")).unwrap();
    b.set_novel_info(&novel(), None, Some("Title B"), None, None)
        .unwrap();
    b.set_reading_position(
        &novel(),
        ReadingPosition {
            number: 1,
            paragraph: 0,
            fraction: 0.0,
        },
    )
    .unwrap();

    // Exchange in both directions, repeatedly, to check idempotence.
    sync(&b, &mut a);
    sync(&a, &mut b);
    sync(&b, &mut a);

    for library in [&a, &b] {
        let names = library.name_mapping(&novel()).unwrap();
        assert_eq!(names["太郎"].english, "Tarou");
        assert_eq!(names["太郎"].votes, 2);
        assert_eq!(library.chapters(&novel()).unwrap()[0].translations, 1);
        assert!(library.reading_position(&novel()).unwrap().is_some());
    }
    assert_eq!(a.novel(&novel()).unwrap(), b.novel(&novel()).unwrap());
    assert_eq!(
        a.name_mapping(&novel()).unwrap(),
        b.name_mapping(&novel()).unwrap()
    );
    // Both agree on the title the later writer set, and keep A's original title.
    let merged = a.novel(&novel()).unwrap().unwrap();
    assert_eq!(merged.translated_title.as_deref(), Some("Title B"));
    assert_eq!(merged.title.as_deref(), Some("題"));
}

#[test]
fn the_newest_scout_limit_wins_and_can_be_lifted() {
    let mut a = Library::open_in_memory().unwrap();
    let mut b = Library::open_in_memory().unwrap();
    assert_eq!(a.scout_limit(&novel()).unwrap(), None);
    a.set_scout_limit(&novel(), None).unwrap();
    assert_eq!(a.last_local_seq(), 0, "there was no limit to lift");

    a.set_scout_limit(&novel(), Some(20)).unwrap();
    a.set_scout_limit(&novel(), Some(20)).unwrap();
    assert_eq!(a.last_local_seq(), 1, "unchanged limits are not recorded");
    sync(&a, &mut b);
    assert_eq!(b.scout_limit(&novel()).unwrap(), Some(20));

    b.set_scout_limit(&novel(), None).unwrap();
    sync(&b, &mut a);
    assert_eq!(a.scout_limit(&novel()).unwrap(), None);

    // The older limit does not come back, whatever order the ops arrive in.
    let mut c = Library::open_in_memory().unwrap();
    sync(&b, &mut c);
    sync(&a, &mut c);
    assert_eq!(c.scout_limit(&novel()).unwrap(), None);
}

#[test]
fn applying_an_op_twice_counts_once_and_needs_its_blobs() {
    let mut a = Library::open_in_memory().unwrap();
    let mut b = Library::open_in_memory().unwrap();
    a.add_name_votes(&novel(), &[("太郎".into(), "Taro".into(), "given".into())])
        .unwrap();
    let vote = a.ops_since(a.device(), 0).unwrap().remove(0);
    assert!(b.apply_remote(&vote).unwrap());
    assert!(!b.apply_remote(&vote).unwrap());
    assert_eq!(b.name_mapping(&novel()).unwrap()["太郎"].votes, 1);

    a.add_source_chapter(&novel(), 1, "第一話", None, "本文")
        .unwrap();
    let chapter = a.ops_since(a.device(), 1).unwrap().remove(0);
    assert!(matches!(chapter.kind, OpKind::SourceChapter { .. }));
    assert!(matches!(
        b.apply_remote(&chapter),
        Err(StoreError::MissingBlob(_))
    ));
}

#[test]
fn local_ops_after_a_remote_op_sort_after_it() {
    let mut a = Library::open_in_memory().unwrap();
    let mut b = Library::open_in_memory().unwrap();
    a.set_novel_info(&novel(), Some("A"), None, None, None)
        .unwrap();
    let mut remote = a.ops_since(a.device(), 0).unwrap().remove(0);
    // A device whose clock runs an hour ahead.
    remote.hlc.wall_ms += 3_600_000;
    b.apply_remote(&remote).unwrap();

    b.set_novel_info(&novel(), Some("B"), None, None, None)
        .unwrap();
    let local = b.ops_since(b.device(), 0).unwrap().remove(0);
    assert!(local.hlc > remote.hlc);
    assert_eq!(
        b.novel(&novel()).unwrap().unwrap().title.as_deref(),
        Some("B")
    );
}

#[test]
fn an_existing_library_is_never_created_and_copies_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite3");
    assert!(matches!(
        Library::open_existing(&path),
        Err(StoreError::NotFound(missing)) if missing == path
    ));
    assert!(!path.exists());

    let device = {
        let mut library = Library::open(&path).unwrap();
        library.add_scout_coverage(&novel(), &[1]).unwrap();
        let copy = dir.path().join("copy.sqlite3");
        library.copy_to(&copy).unwrap();
        library.device().clone()
    };
    for path in [path, dir.path().join("copy.sqlite3")] {
        let library = Library::open_existing(&path).unwrap();
        assert_eq!(library.device(), &device);
        assert_eq!(library.last_local_seq(), 1);
        assert!(library.scout_coverage(&novel()).unwrap().contains(&1));
    }
}

#[test]
fn reopening_keeps_device_and_continues_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested/library.sqlite3");
    let device = {
        let mut library = Library::open(&path).unwrap();
        library.add_scout_coverage(&novel(), &[1]).unwrap();
        library.device().clone()
    };
    let mut library = Library::open(&path).unwrap();
    assert_eq!(library.device(), &device);
    library.add_scout_coverage(&novel(), &[2]).unwrap();
    let seqs: Vec<u64> = library
        .ops_since(&device, 0)
        .unwrap()
        .iter()
        .map(|op| op.seq)
        .collect();
    assert_eq!(seqs, [1, 2]);
}

#[test]
fn settings_converge_on_the_latest_write_per_key() {
    use serde_json::json;
    let mut a = Library::open_in_memory().unwrap();
    let mut b = Library::open_in_memory().unwrap();

    a.set_setting("api.model", json!("model-a")).unwrap();
    a.set_setting("translation.retries", json!(3)).unwrap();
    sync(&a, &mut b);
    // B writes after seeing A's values, so B's write wins for that key alone.
    b.set_setting("api.model", json!("model-b")).unwrap();
    b.set_setting("cookies.pixiv", serde_json::Value::Null)
        .unwrap();

    sync(&b, &mut a);
    sync(&a, &mut b);
    sync(&b, &mut a);

    let settings = a.settings().unwrap();
    assert_eq!(settings, b.settings().unwrap());
    assert_eq!(settings["api.model"], json!("model-b"));
    assert_eq!(settings["translation.retries"], json!(3));
    assert_eq!(
        settings["cookies.pixiv"],
        serde_json::Value::Null,
        "a cleared value is kept as null"
    );
}

#[test]
fn activity_records_when_a_novel_was_added_translated_and_read() {
    let mut library = Library::open_in_memory().unwrap();
    assert_eq!(
        library.novel_activity(&novel()).unwrap(),
        tsundoku_store::NovelActivity::default()
    );
    library
        .set_novel_info(&novel(), Some("無職転生"), None, None, None)
        .unwrap();
    let added = library.novel_activity(&novel()).unwrap().added_ms.unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let source = library
        .add_source_chapter(&novel(), 1, "第一話", None, "本文")
        .unwrap();
    library
        .add_translation(translation(&source, "m", "Text"))
        .unwrap();
    let activity = library.novel_activity(&novel()).unwrap();
    assert_eq!(activity.added_ms, Some(added));
    assert!(activity.translated_ms.unwrap() > added);
    assert_eq!(activity.read_ms, None);

    library
        .set_reading_position(
            &novel(),
            ReadingPosition {
                number: 1,
                paragraph: 0,
                fraction: 0.0,
            },
        )
        .unwrap();
    let read = library.novel_activity(&novel()).unwrap().read_ms.unwrap();
    assert!(read >= activity.translated_ms.unwrap());
}

#[test]
fn each_chapter_keeps_its_own_place_and_mark() {
    let at = |number, paragraph| ReadingPosition {
        number,
        paragraph,
        fraction: 0.25,
    };
    let mut a = Library::open_in_memory().unwrap();
    a.set_reading_position(&novel(), at(1, 3)).unwrap();
    a.set_reading_position(&novel(), at(2, 5)).unwrap();
    let progress = a.chapter_progress(&novel()).unwrap();
    assert_eq!(progress[&1].position, Some(at(1, 3)));
    assert_eq!(progress[&2].position, Some(at(2, 5)));
    assert!(!progress[&1].read);
    assert_eq!(a.reading_position(&novel()).unwrap(), Some(at(2, 5)));

    // A mark forgets the place; marking again changes nothing.
    assert!(a.mark_chapters(&novel(), &[1, 1, 3], true).unwrap());
    let ops = a.last_local_seq();
    assert!(!a.mark_chapters(&novel(), &[1, 3], true).unwrap());
    assert!(!a.mark_chapters(&novel(), &[9], false).unwrap());
    assert_eq!(a.last_local_seq(), ops);
    let progress = a.chapter_progress(&novel()).unwrap();
    assert!(progress[&1].read && progress[&3].read);
    assert_eq!(progress[&1].position, None);

    // Reading it again keeps the mark, and gives it a place.
    a.set_reading_position(&novel(), at(1, 1)).unwrap();
    let again = a.chapter_progress(&novel()).unwrap()[&1].clone();
    assert!(again.read);
    assert_eq!(again.position, Some(at(1, 1)));

    // The latest mark wins on every device, whatever order the ops arrive in.
    let mut b = Library::open_in_memory().unwrap();
    sync(&a, &mut b);
    b.mark_chapters(&novel(), &[1, 2], false).unwrap();
    let mut c = Library::open_in_memory().unwrap();
    sync(&b, &mut c);
    sync(&a, &mut c);
    sync(&b, &mut a);
    let merged = a.chapter_progress(&novel()).unwrap();
    assert!(!merged[&1].read && merged[&1].position.is_none());
    assert!(!merged[&2].read && merged[&2].position.is_none());
    assert!(merged[&3].read);
    assert_eq!(merged, b.chapter_progress(&novel()).unwrap());
    assert_eq!(merged, c.chapter_progress(&novel()).unwrap());
}

/// A library with one translated and partly read chapter of [`novel`].
fn stocked() -> Library {
    let mut library = Library::open_in_memory().unwrap();
    library
        .set_novel_info(
            &novel(),
            Some("題"),
            Some("Title"),
            Some("https://x/n1"),
            None,
        )
        .unwrap();
    let source = library
        .add_source_chapter(&novel(), 1, "一", None, "本文")
        .unwrap();
    library
        .add_translation(translation(&source, "m", "Text"))
        .unwrap();
    library
        .add_name_votes(&novel(), &[("名".into(), "Mei".into(), "given".into())])
        .unwrap();
    library
        .set_name(&novel(), "名", Some("May"), "given")
        .unwrap();
    library.add_scout_coverage(&novel(), &[1]).unwrap();
    library.set_scout_limit(&novel(), Some(5)).unwrap();
    library
        .set_reading_position(
            &novel(),
            ReadingPosition {
                number: 1,
                paragraph: 0,
                fraction: 0.5,
            },
        )
        .unwrap();
    library
}

/// Asserts that nothing of [`novel`] is left.
fn assert_gone(library: &Library) {
    assert!(library.novel(&novel()).unwrap().is_none());
    assert!(library.novels().unwrap().is_empty());
    assert!(library.trashed_novels().unwrap().is_empty());
    assert!(library.chapters(&novel()).unwrap().is_empty());
    assert!(library.translations(&novel(), 1).unwrap().is_empty());
    assert!(library.name_mapping(&novel()).unwrap().is_empty());
    assert!(library.scout_coverage(&novel()).unwrap().is_empty());
    assert_eq!(library.scout_limit(&novel()).unwrap(), None);
    assert_eq!(library.reading_position(&novel()).unwrap(), None);
    assert!(library.chapter_progress(&novel()).unwrap().is_empty());
    let source = tsundoku_store::BlobHash::of("本文".as_bytes());
    assert!(!library.has_blob(&source).unwrap());
}

#[test]
fn a_trashed_novel_is_out_of_the_library_until_it_is_restored() {
    let mut library = stocked();
    assert!(library.set_trashed(&novel(), true).unwrap());
    assert!(!library.set_trashed(&novel(), true).unwrap(), "no news");
    assert!(library.novels().unwrap().is_empty());
    assert!(library.novel(&novel()).unwrap().is_some());
    let trashed = library.trashed_novels().unwrap();
    assert_eq!(trashed[0].0.key, novel());
    assert!(trashed[0].1 > 0);

    let mut other = Library::open_in_memory().unwrap();
    sync(&library, &mut other);
    assert!(other.is_trashed(&novel()).unwrap());
    assert!(other.set_trashed(&novel(), false).unwrap());
    sync(&other, &mut library);
    assert_eq!(library.novels().unwrap().len(), 1);
    assert_eq!(library.chapters(&novel()).unwrap().len(), 1);

    let unknown = NovelKey::new("syosetu", "n404");
    assert!(!library.set_trashed(&unknown, true).unwrap());
}

#[test]
fn deleting_a_novel_for_good_leaves_nothing_of_it_on_any_device() {
    let mut a = stocked();
    let mut b = Library::open_in_memory().unwrap();
    sync(&a, &mut b);
    b.set_trashed(&novel(), true).unwrap();
    b.purge_novel(&novel()).unwrap();
    assert_gone(&b);

    for op in b.ops_since(b.device(), 0).unwrap() {
        a.apply_remote(&op).unwrap();
    }
    a.drop_dead_blobs().unwrap();
    assert_gone(&a);

    // The log keeps its sequence, without the content.
    let ops = a.ops_since(a.device(), 0).unwrap();
    assert_eq!(ops.len() as u64, a.last_local_seq());
    assert!(ops.iter().all(|op| op.kind == OpKind::Erased));
}

#[test]
fn a_deletion_counts_the_same_in_whichever_order_ops_arrive() {
    let mut a = stocked();
    let old = a.ops_since(a.device(), 0).unwrap();
    let mut b = Library::open_in_memory().unwrap();
    sync(&a, &mut b);
    b.purge_novel(&novel()).unwrap();
    // Added again after that, with a different chapter and one more vote.
    b.set_novel_info(&novel(), Some("題"), None, None, None)
        .unwrap();
    b.add_source_chapter(&novel(), 2, "二", None, "続き")
        .unwrap();
    b.add_name_votes(&novel(), &[("名".into(), "Mei".into(), "given".into())])
        .unwrap();
    let new = b.ops_since(b.device(), 0).unwrap();

    let check = |library: &Library| {
        let numbers: Vec<u32> = library
            .chapters(&novel())
            .unwrap()
            .iter()
            .map(|chapter| chapter.number)
            .collect();
        assert_eq!(numbers, [2]);
        assert_eq!(library.novels().unwrap()[0].translated_title, None);
        assert_eq!(library.name_mapping(&novel()).unwrap()["名"].votes, 1);
        assert!(library.was_purged(&novel()).unwrap());
    };
    check(&b);

    // The deletion last, or first, with the old ops needing no texts then.
    let mut last = Library::open_in_memory().unwrap();
    last.put_blob("本文".as_bytes()).unwrap();
    last.put_blob(&a.blob(old[2].kind.blobs()[0]).unwrap().unwrap())
        .unwrap();
    last.put_blob("続き".as_bytes()).unwrap();
    for op in new.iter().rev().chain(&old) {
        last.apply_remote(op).unwrap();
    }
    check(&last);
    let mut first = Library::open_in_memory().unwrap();
    first.put_blob("続き".as_bytes()).unwrap();
    assert_eq!(first.blobs_needed(&new).unwrap(), []);
    first.apply_remote(&new[0]).unwrap();
    assert_eq!(first.blobs_needed(&old).unwrap(), []);
    for op in old.iter().chain(&new[1..]) {
        first.apply_remote(op).unwrap();
    }
    check(&first);

    for op in &new {
        for hash in op.kind.blobs() {
            a.put_blob(&b.blob(hash).unwrap().unwrap()).unwrap();
        }
        a.apply_remote(op).unwrap();
    }
    check(&a);
}

#[test]
fn a_job_still_running_elsewhere_does_not_bring_a_deleted_novel_back() {
    let mut a = stocked();
    let mut b = Library::open_in_memory().unwrap();
    sync(&a, &mut b);
    b.purge_novel(&novel()).unwrap();
    for op in b.ops_since(b.device(), 0).unwrap() {
        a.apply_remote(&op).unwrap();
    }
    // The job on `a` goes on with the next chapter; it named the novel when it started.
    a.add_source_chapter(&novel(), 2, "二", None, "続き")
        .unwrap();
    assert!(a.novels().unwrap().is_empty());
}

#[test]
fn a_text_another_novel_has_too_survives_a_deletion() {
    let mut library = stocked();
    let twin = NovelKey::new("kakuyomu", "1");
    library
        .add_source_chapter(&twin, 1, "一", None, "本文")
        .unwrap();
    library.purge_novel(&novel()).unwrap();
    let chapter = library.source_chapter(&twin, 1).unwrap().unwrap();
    assert_eq!(chapter.text, "本文");
}
