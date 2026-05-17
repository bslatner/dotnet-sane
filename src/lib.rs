pub mod file_style;
pub mod safe_write;
pub mod text_file;

pub type DynError = Box<dyn std::error::Error>;
pub type Result<T> = std::result::Result<T, DynError>;
