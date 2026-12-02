use crate::{CoreError, CoreResult, jdbc::RuntimeConfig};
use std::path::{Path, PathBuf};
#[derive(Clone, Debug)]
pub struct RuntimePaths {
    pub java_path: PathBuf,
    pub worker_jar: PathBuf,
}
impl RuntimePaths {
    pub fn discover() -> CoreResult<Self> {
        let java = std::env::var_os("DB_WORKBENCH_JAVA");
        let worker = std::env::var_os("DB_WORKBENCH_WORKER");
        if java.is_some() || worker.is_some() {
            return match (java, worker) {
                (Some(java), Some(worker)) => Self::explicit(java.into(), worker.into()),
                _ => Err(CoreError::Validation(
                    "Set both DB_WORKBENCH_JAVA and DB_WORKBENCH_WORKER for development overrides"
                        .into(),
                )),
            };
        }
        let executable = std::env::current_exe()
            .map_err(|_| CoreError::Validation("Cannot locate the app executable".into()))?;
        Self::for_executable(&executable)
    }
    pub fn for_executable(executable: &Path) -> CoreResult<Self> {
        let parent = executable
            .parent()
            .ok_or_else(|| CoreError::Validation("Cannot locate app resources".into()))?;
        let resources = if parent.file_name().is_some_and(|name| name == "MacOS") {
            parent
                .parent()
                .ok_or_else(|| CoreError::Validation("Invalid application bundle".into()))?
                .join("Resources")
        } else {
            parent.to_path_buf()
        };
        let java = resources
            .join("runtime")
            .join("bin")
            .join(if cfg!(windows) { "java.exe" } else { "java" });
        Self::explicit(java, resources.join("worker/jdbc-worker.jar"))
    }
    pub fn explicit(java_path: PathBuf, worker_jar: PathBuf) -> CoreResult<Self> {
        if !java_path.is_absolute()
            || !worker_jar.is_absolute()
            || !java_path.is_file()
            || !worker_jar.is_file()
        {
            return Err(CoreError::Validation("Bundled Java runtime or JDBC worker is missing. Reinstall the package, or set both explicit development paths.".into()));
        }
        #[cfg(windows)]
        if !java_path.as_os_str().as_encoded_bytes().is_ascii() {
            return Err(CoreError::Validation(
                r"Java 17 requires an ASCII installation path on Windows. Move the app folder to a path such as C:\Apps\DBWorkbench. Profile, database and driver files can stay where they are.".into(),
            ));
        }
        Ok(Self {
            java_path,
            worker_jar,
        })
    }
    pub fn config(&self) -> RuntimeConfig {
        RuntimeConfig {
            java_path: self.java_path.clone(),
            worker_jar: self.worker_jar.clone(),
            ..Default::default()
        }
    }
}
