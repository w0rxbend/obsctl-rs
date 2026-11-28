use std::path::PathBuf;

#[derive(Debug, Clone, Default)]
pub struct ServerOptions {
    pub config_path: Option<PathBuf>,
}
