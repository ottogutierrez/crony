use chrono::Utc;
use crony::jobs::{model::Job, store::JobStore};
use tempfile::tempdir;
use uuid::Uuid;

fn make_job(name: &str) -> Job {
    Job {
        id: Uuid::new_v4(),
        name: name.to_string(),
        description: format!("desc for {}", name),
        tags: vec!["tag1".to_string()],
        command: "echo hi".to_string(),
        schedule: "0 9 * * 1".to_string(),
        timeout_secs: None,
        paused: false,
        acknowledged_at: None,
        created_at: Utc::now(),
    }
}

#[test]
fn round_trip_single_job() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("jobs.toml");

    let mut store = JobStore::load_from(&path).unwrap();
    let job = make_job("alpha");
    let id = job.id;
    store.add(job);
    store.save_to(&path).unwrap();

    let store2 = JobStore::load_from(&path).unwrap();
    assert_eq!(store2.jobs().len(), 1);
    assert_eq!(store2.jobs()[0].id, id);
    assert_eq!(store2.jobs()[0].name, "alpha");
}

#[test]
fn crud_operations() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("jobs.toml");

    let mut store = JobStore::load_from(&path).unwrap();

    // Add two jobs
    let job_a = make_job("alpha");
    let job_b = make_job("beta");
    let id_a = job_a.id;
    let id_b = job_b.id;
    store.add(job_a.clone());
    store.add(job_b.clone());
    store.save_to(&path).unwrap();

    let mut store2 = JobStore::load_from(&path).unwrap();
    assert_eq!(store2.jobs().len(), 2);

    // Update job_a
    let mut updated = job_a.clone();
    updated.name = "alpha-v2".to_string();
    store2.update(updated).unwrap();
    store2.save_to(&path).unwrap();

    let store3 = JobStore::load_from(&path).unwrap();
    assert_eq!(store3.get(&id_a).unwrap().name, "alpha-v2");

    // Remove job_b
    let mut store4 = store3;
    store4.remove(&id_b).unwrap();
    store4.save_to(&path).unwrap();

    let store5 = JobStore::load_from(&path).unwrap();
    assert_eq!(store5.jobs().len(), 1);
    assert!(store5.get(&id_b).is_none());
    assert!(store5.get(&id_a).is_some());
}

#[test]
fn atomic_write_no_tmp_left_behind() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("jobs.toml");

    let mut store = JobStore::load_from(&path).unwrap();
    store.add(make_job("gamma"));
    store.save_to(&path).unwrap();

    let tmp = path.with_extension("toml.tmp");
    assert!(!tmp.exists(), ".toml.tmp should not remain after successful save");
}

#[test]
fn load_from_save_to_explicit_paths() {
    let dir = tempdir().unwrap();
    let path_a = dir.path().join("a.toml");
    let path_b = dir.path().join("b.toml");

    let mut store = JobStore::load_from(&path_a).unwrap();
    store.add(make_job("delta"));
    store.save_to(&path_a).unwrap();
    store.save_to(&path_b).unwrap();

    let store_a = JobStore::load_from(&path_a).unwrap();
    let store_b = JobStore::load_from(&path_b).unwrap();
    assert_eq!(store_a.jobs().len(), store_b.jobs().len());
    assert_eq!(store_a.jobs()[0].name, store_b.jobs()[0].name);
}

#[test]
fn empty_store_loads_cleanly() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("empty.toml");
    let store = JobStore::load_from(&path).unwrap();
    assert!(store.jobs().is_empty());
}

#[test]
fn update_nonexistent_returns_err() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("jobs.toml");
    let mut store = JobStore::load_from(&path).unwrap();
    let result = store.update(make_job("phantom"));
    assert!(result.is_err());
}

#[test]
fn remove_nonexistent_returns_err() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("jobs.toml");
    let mut store = JobStore::load_from(&path).unwrap();
    let result = store.remove(&Uuid::new_v4());
    assert!(result.is_err());
}
