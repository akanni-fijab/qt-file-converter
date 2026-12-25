pub mod commands;
pub mod discover;
pub mod formats;
pub mod history;
pub mod runner;
pub mod upscale;

pub use commands::{
    clean_error, clean_error_max, palette_path, path_key, unique_output_path, BackendError, CommandSpec,
    ConversionJob, GifFps, GifOptions, GifWidth, ProgressMode,
};
pub use discover::{detect_backends, find_binary, BackendInfo, BackendSet};
pub use formats::{Category, Format};
pub use history::{HistoryCounts, HistoryEntry, HistoryStore, RecordParams, FAILED, SUCCESS};
pub use runner::{run_batch, spawn_batch, RunnerEvent, ScheduledJob};
