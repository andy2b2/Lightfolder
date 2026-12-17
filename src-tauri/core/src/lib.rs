//! Lightfolder's index, folder scanner, metadata reader, thumbnail maker,
//! and the views the grid shows.
//!
//! Nothing here knows about the window, so all of it can be tested and
//! measured from the command line.

pub mod batch;
pub mod changer;
pub mod copy;
pub mod delete;
pub mod disk;
pub mod duplicates;
pub mod export;
pub mod folder_rename;
pub mod index;
pub mod library;
pub mod listing;
pub mod marks;
pub mod media;
pub mod memory;
pub mod metadata;
pub mod moves;
pub mod pace;
pub mod rotate;
pub mod scanner;
pub mod search;
pub mod settings;
mod stills;
pub mod thumbs;
pub mod views;

use std::fmt;

#[derive(Debug)]
pub enum Error {
    Index(rusqlite::Error),
    Io(std::io::Error),
    /// The index file was written by a later Lightfolder than this one.
    IndexTooNew {
        found: u32,
        supported: u32,
    },
    NotAFolder(String),
    UnsupportedPath(String),
    UnknownLibraryFolder(i64),
    /// An item number no longer fits in the four bytes the grid uses.
    TooManyItems,
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Index(error) => write!(f, "The index could not be read or written: {error}"),
            Error::Io(error) => write!(f, "{error}"),
            Error::IndexTooNew { found, supported } => write!(
                f,
                "The index was made by a newer version of Lightfolder (layout {found}; this version understands up to {supported})."
            ),
            Error::NotAFolder(path) => write!(f, "{path} is not a folder."),
            Error::UnsupportedPath(path) => {
                write!(
                    f,
                    "{path} has a name Lightfolder cannot store, so it was not added."
                )
            }
            Error::UnknownLibraryFolder(id) => write!(f, "There is no library folder number {id}."),
            Error::TooManyItems => write!(
                f,
                "The index has handed out more item numbers than Lightfolder can show. Removing every folder and adding them again starts the numbers afresh."
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Index(error)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io(error)
    }
}
