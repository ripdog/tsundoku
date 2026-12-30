//! Trash and permanent deletion, driven through the facade. In its own file because the
//! app's folders can only be set once per process.

use tsundoku_ffi::{AppListener, KeyWrapper, Tsundoku, TsundokuError};
use tsundoku_store::{Library, NovelKey};

struct Quiet;

impl AppListener for Quiet {
    fn queue_changed(&self) {}
    fn library_changed(&self) {}
    fn sync_changed(&self) {}
    fn settings_changed(&self) {}
}

struct Plain;

impl KeyWrapper for Plain {
    fn wrap(&self, secret: Vec<u8>) -> Result<Vec<u8>, TsundokuError> {
        Ok(secret)
    }
    fn unwrap(&self, wrapped: Vec<u8>) -> Result<Vec<u8>, TsundokuError> {
        Ok(wrapped)
    }
}

fn value(response: String) -> serde_json::Value {
    let response: serde_json::Value = serde_json::from_str(&response).unwrap();
    assert_eq!(response["ok"], true, "{response}");
    response["value"].clone()
}

#[test]
fn a_novel_goes_to_the_trash_and_from_there_for_good() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    {
        let mut library = Library::open(&data.join("library.sqlite3")).unwrap();
        for id in ["n1", "n2"] {
            let novel = NovelKey::new("test", id);
            let url = format!("test://{id}");
            library
                .set_novel_info(&novel, Some("題"), None, Some(&url), None)
                .unwrap();
            library
                .add_source_chapter(&novel, 1, "話", None, "本文")
                .unwrap();
        }
    }
    let app = Tsundoku::new(
        home.path().join("config").display().to_string(),
        data.display().to_string(),
        "Test phone".to_string(),
        Box::new(Quiet),
        Box::new(Plain),
    )
    .unwrap();
    let stories = home.path().join("stories");
    let folder = stories.join("[test: n1] Title");
    std::fs::create_dir_all(folder.join("Original")).unwrap();
    std::fs::create_dir_all(stories.join("[test: n2] Title")).unwrap();
    let mut config = value(app.settings())["config"].clone();
    config["paths"]["output_directory"] = stories.display().to_string().into();
    value(app.save_settings(config.to_string()));

    let count = |novels: String| value(novels).as_array().unwrap().len();
    let fails = |response: String| {
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["ok"], false);
    };

    // Nothing is deleted straight from the library.
    fails(app.purge_novel("test:n1".into(), true));
    assert_eq!(count(app.novels("title".into())), 2);

    value(app.trash_novel("test:n1".into()));
    assert_eq!(count(app.novels("title".into())), 1);
    let trash = value(app.trash());
    assert_eq!(trash[0]["key"], "test:n1");
    assert_eq!(trash[0]["folder"], folder.display().to_string());

    value(app.restore_novel("test:n1".into()));
    assert_eq!(count(app.novels("title".into())), 2);
    assert_eq!(count(app.trash()), 0);

    for key in ["test:n1", "test:n2"] {
        value(app.trash_novel(key.into()));
    }
    value(app.purge_novel("test:n1".into(), true));
    value(app.purge_novel("test:n2".into(), false));
    assert_eq!(count(app.trash()), 0);
    assert_eq!(count(app.novels("title".into())), 0);
    fails(app.reader("test:n1".into(), 1, None, false));
    assert!(!folder.exists());
    assert!(stories.join("[test: n2] Title").exists());
}
