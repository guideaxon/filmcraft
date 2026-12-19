use serde_json::json;

use super::*;

/// A policy with one read root and one write root, each a fresh temp directory, plus a file
/// already sitting in the read root (so read checks have something real to canonicalize).
struct Fixture {
    _read_dir: tempfile::TempDir,
    _write_dir: tempfile::TempDir,
    _outside_dir: tempfile::TempDir,
    read_root: PathBuf,
    write_root: PathBuf,
    outside: PathBuf,
    policy: PathPolicy,
}

fn fixture() -> Fixture {
    let read_dir = tempfile::tempdir().unwrap();
    let write_dir = tempfile::tempdir().unwrap();
    let outside_dir = tempfile::tempdir().unwrap();
    std::fs::write(read_dir.path().join("clip.mp4"), b"x").unwrap();
    std::fs::write(outside_dir.path().join("secret.txt"), b"x").unwrap();
    let policy = PathPolicy::new(vec![read_dir.path().to_path_buf()], vec![write_dir.path().to_path_buf()]).unwrap();
    Fixture {
        read_root: read_dir.path().to_path_buf(),
        write_root: write_dir.path().to_path_buf(),
        outside: outside_dir.path().to_path_buf(),
        _read_dir: read_dir,
        _write_dir: write_dir,
        _outside_dir: outside_dir,
        policy,
    }
}

#[test]
fn new_rejects_a_root_that_does_not_exist() {
    let missing = std::env::temp_dir().join("fc-path-policy-missing-root-does-not-exist");
    assert!(PathPolicy::new(vec![missing], vec![]).is_err());
}

#[test]
fn import_is_allowed_inside_the_read_root_and_rejected_outside() {
    let f = fixture();
    let inside = f.read_root.join("clip.mp4");
    f.policy.check("file.import", &json!({"paths": [inside.to_string_lossy()]})).unwrap();

    let outside = f.outside.join("secret.txt");
    let err = f.policy.check("file.import", &json!({"paths": [outside.to_string_lossy()]})).unwrap_err();
    assert!(err.to_string().contains("not allowed"), "{err}");
}

#[test]
fn a_read_command_may_also_read_back_a_file_under_the_write_root() {
    // A client that exported to the write root should be able to import that file back, so read
    // access covers both roots, not just the read root.
    let f = fixture();
    let write_only = f.write_root.join("exported.mp4");
    std::fs::write(&write_only, b"x").unwrap();
    f.policy.check("file.import", &json!({"paths": [write_only.to_string_lossy()]})).unwrap();
}

#[test]
fn save_as_is_allowed_inside_the_write_root_and_rejected_outside_and_in_the_read_root() {
    let f = fixture();
    // `file.saveAs` writes a file that doesn't exist yet: the parent directory is what must
    // resolve inside the write root.
    let inside = f.write_root.join("project.fcproj");
    f.policy.check("file.saveAs", &json!({"path": inside.to_string_lossy()})).unwrap();

    let in_read_root = f.read_root.join("project.fcproj");
    let err = f.policy.check("file.saveAs", &json!({"path": in_read_root.to_string_lossy()})).unwrap_err();
    assert!(err.to_string().contains("not allowed"), "{err}");

    let outside = f.outside.join("project.fcproj");
    assert!(f.policy.check("file.saveAs", &json!({"path": outside.to_string_lossy()})).is_err());
}

#[test]
fn an_unrecognized_command_may_only_use_paths_under_the_write_root() {
    let f = fixture();
    let in_write = f.write_root.join("out.bin");
    f.policy.check("some.futureCommand", &json!({"path": in_write.to_string_lossy()})).unwrap();

    // can't tell read from write, so the read-only root and anywhere else are refused
    let in_read = f.read_root.join("clip.mp4");
    assert!(f.policy.check("some.futureCommand", &json!({"path": in_read.to_string_lossy()})).is_err());
    let outside = f.outside.join("secret.txt");
    assert!(f.policy.check("some.futureCommand", &json!({"path": outside.to_string_lossy()})).is_err());
}

#[test]
fn commands_without_path_parameters_are_unaffected() {
    let f = fixture();
    f.policy.check("edit.undo", &json!({})).unwrap();
    f.policy.check("playhead.set", &json!({"seconds": 1.0})).unwrap();
}

#[test]
fn a_command_s_non_path_parameters_are_ignored() {
    let f = fixture();
    // `file.save`'s `path` is optional; omitting it (saving back over the already-open project)
    // must not be rejected for "missing" a path.
    f.policy.check("file.save", &json!({})).unwrap();
}

#[test]
fn dot_dot_through_a_missing_directory_cannot_escape_the_write_root() {
    let f = fixture();
    // `new` doesn't exist, so lexical folding (Windows) would land outside the root.
    let sneaky = format!("{}/new/../../{}/x.fcproj", f.write_root.display(), f.outside.file_name().unwrap().to_string_lossy());
    assert!(f.policy.check("file.saveAs", &json!({"path": sneaky})).is_err());
}

#[test]
fn relative_paths_are_refused() {
    let f = fixture();
    assert!(f.policy.check("file.import", &json!({"paths": ["clip.mp4"]})).is_err());
}

#[test]
fn a_path_parameter_of_an_unexpected_shape_is_refused() {
    let f = fixture();
    assert!(f.policy.check("file.import", &json!({"paths": [1]})).is_err());
    assert!(f.policy.check("file.open", &json!({"path": {"a": 1}})).is_err());
}

#[test]
fn an_unlisted_path_key_of_a_listed_command_is_still_confined() {
    let f = fixture();
    let outside = f.outside.join("secret.txt");
    assert!(f.policy.check("file.saveAs", &json!({"destination": outside.to_string_lossy()})).is_err());
}

#[test]
fn engine_execute_over_the_control_channel_is_checked_like_a_direct_command() {
    let f = fixture();
    let outside = f.outside.join("p.fcproj");
    let call = json!({"command": "file.saveAs", "params": {"path": outside.to_string_lossy()}});
    assert!(f.policy.check_control("engine.execute", &call).is_err());
    assert!(f.policy.check_control("ui.screenshot", &json!({"path": outside.to_string_lossy()})).is_err());
    let ok = f.write_root.join("p.fcproj");
    f.policy.check_control("engine.execute", &json!({"command": "file.saveAs", "params": {"path": ok.to_string_lossy()}})).unwrap();
}

#[test]
fn a_dir_param_must_be_inside_a_write_root() {
    let f = fixture();
    let inside = f.write_root.join("audio");
    std::fs::create_dir_all(&inside).unwrap();
    assert!(f.policy.check("clip.extractAudio", &json!({"dir": inside.to_string_lossy()})).is_ok());
    assert!(f.policy.check("clip.extractAudio", &json!({"dir": f.outside.to_string_lossy()})).is_err());
    assert!(f.policy.check("some.futureCommand", &json!({"dir": f.outside.to_string_lossy()})).is_err());
}

#[test]
fn commands_that_default_to_a_folder_of_their_own_must_be_given_a_dir() {
    let f = fixture();
    for id in ["clip.extractAudio", "audio.voiceover.stop", "tts.create", "tts.edit"] {
        assert!(f.policy.check(id, &json!({})).is_err(), "{id} without `dir` would write outside the roots");
    }
}
