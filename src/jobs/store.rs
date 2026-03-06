use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use uuid::Uuid;

use super::model::Job;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
struct JobsFile {
    #[serde(default)]
    jobs: Vec<Job>,
}

#[derive(Debug, Clone)]
pub struct JobStore {
    jobs: Vec<Job>,
    path: Option<PathBuf>,
}

impl JobStore {
    pub fn load() -> Result<JobStore> {
        let path = Self::default_path()?;
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Result<JobStore> {
        if !path.exists() {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("create dir {}", parent.display()))?;
            }
            return Ok(JobStore { jobs: vec![], path: Some(path.to_path_buf()) });
        }

        let content = std::fs::read_to_string(path)
            .with_context(|| format!("read {}", path.display()))?;

        if content.trim().is_empty() {
            return Ok(JobStore { jobs: vec![], path: Some(path.to_path_buf()) });
        }

        let file: JobsFile = toml::from_str(&content)
            .with_context(|| format!("parse {}", path.display()))?;

        Ok(JobStore { jobs: file.jobs, path: Some(path.to_path_buf()) })
    }

    pub fn save(&self) -> Result<()> {
        let path = self
            .path
            .as_deref()
            .map(|p| p.to_path_buf())
            .unwrap_or(Self::default_path()?);
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create dir {}", parent.display()))?;
        }

        let file = JobsFile { jobs: self.jobs.clone() };
        let content = toml::to_string_pretty(&file).context("serialize jobs")?;

        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, &content)
            .with_context(|| format!("write tmp {}", tmp.display()))?;
        std::fs::rename(&tmp, path)
            .with_context(|| format!("rename {} -> {}", tmp.display(), path.display()))?;

        Ok(())
    }

    pub fn add(&mut self, job: Job) {
        self.jobs.push(job);
    }

    pub fn update(&mut self, job: Job) -> Result<()> {
        let pos = self
            .jobs
            .iter()
            .position(|j| j.id == job.id)
            .with_context(|| format!("job {} not found", job.id))?;
        self.jobs[pos] = job;
        Ok(())
    }

    pub fn remove(&mut self, id: &Uuid) -> Result<()> {
        let pos = self
            .jobs
            .iter()
            .position(|j| j.id == *id)
            .with_context(|| format!("job {} not found", id))?;
        self.jobs.remove(pos);
        Ok(())
    }

    pub fn get(&self, id: &Uuid) -> Option<&Job> {
        self.jobs.iter().find(|j| j.id == *id)
    }

    pub fn jobs(&self) -> &[Job] {
        &self.jobs
    }

    fn default_path() -> Result<PathBuf> {
        let dir = dirs::config_dir().context("cannot determine config dir")?;
        Ok(dir.join("crony").join("jobs.toml"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use tempfile::tempdir;
    use uuid::Uuid;

    fn make_job(name: &str) -> Job {
        Job {
            id: Uuid::new_v4(),
            name: name.to_string(),
            description: String::new(),
            tags: vec![],
            command: "echo hi".to_string(),
            schedule: "0 * * * *".to_string(),
            timeout_secs: None,
            paused: false,
            acknowledged_at: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn round_trip() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("jobs.toml");

        let mut store = JobStore::load_from(&path).unwrap();
        let job = make_job("test");
        let id = job.id;
        store.add(job);
        store.save_to(&path).unwrap();

        let store2 = JobStore::load_from(&path).unwrap();
        assert_eq!(store2.jobs().len(), 1);
        assert_eq!(store2.jobs()[0].id, id);
    }

    #[test]
    fn crud() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("jobs.toml");

        let mut store = JobStore::load_from(&path).unwrap();
        let mut job = make_job("alpha");
        let id = job.id;
        store.add(job.clone());
        store.save_to(&path).unwrap();

        job.name = "alpha-updated".to_string();
        store.update(job).unwrap();
        store.save_to(&path).unwrap();

        let store2 = JobStore::load_from(&path).unwrap();
        assert_eq!(store2.get(&id).unwrap().name, "alpha-updated");

        let mut store3 = store2;
        store3.remove(&id).unwrap();
        store3.save_to(&path).unwrap();

        let store4 = JobStore::load_from(&path).unwrap();
        assert!(store4.get(&id).is_none());
    }

    #[test]
    fn atomic_write_no_tmp_left() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("jobs.toml");

        let mut store = JobStore::load_from(&path).unwrap();
        store.add(make_job("beta"));
        store.save_to(&path).unwrap();

        let tmp = path.with_extension("toml.tmp");
        assert!(!tmp.exists(), ".tmp file should not remain after save");
    }
}
