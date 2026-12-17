//! The few things Lightfolder remembers between runs about how the window
//! was left: the thumbnail size, the sort order, and so on (v1 plan,
//! section 5). The window decides what they mean; the core only keeps each
//! one's name and its value as text.
//!
//! They live in the index, so deleting the index puts them back to how a
//! new copy of Lightfolder starts. Nothing here touches a photo.

use std::collections::HashMap;

use crate::Result;
use crate::library::Library;

/// A setting's name is a short word, so that a muddled request cannot fill
/// the index with rubbish.
const LONGEST_NAME: usize = 40;
/// The longest value kept. The list of closed folders of a very large
/// library is the only one that could come near it.
const LONGEST_VALUE: usize = 1024 * 1024;

fn is_a_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= LONGEST_NAME
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

impl Library {
    /// Every remembered setting, by name.
    pub fn settings(&self) -> Result<HashMap<String, String>> {
        self.index.read(|connection| {
            connection
                .prepare_cached("SELECT name, value FROM settings")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect()
        })
    }

    /// Remembers one setting, in place of what was remembered under that
    /// name. Returns whether it was kept: a name that is not a short word,
    /// or a value too long to be one, is not.
    pub fn remember_setting(&self, name: &str, value: &str) -> Result<bool> {
        if !is_a_name(name) || value.len() > LONGEST_VALUE {
            return Ok(false);
        }
        let (name, value) = (name.to_owned(), value.to_owned());
        let stored_name = name.clone();
        let stored_value = value.clone();
        let kept = self.index.write(move |transaction| {
            transaction.execute(
                "INSERT INTO settings (name, value) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET value = excluded.value",
                [&stored_name, &stored_value],
            )?;
            Ok(true)
        })?;
        if kept {
            self.pace().apply_one(&name, &value);
        }
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn library_at(path: &std::path::Path) -> Arc<Library> {
        Library::open(path, Arc::new(|| {})).unwrap()
    }

    #[test]
    fn a_new_library_remembers_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let library = library_at(&folder.path().join("index.db"));
        assert!(library.settings().unwrap().is_empty());
    }

    #[test]
    fn settings_are_still_there_after_closing_and_opening_again() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");
        {
            let library = library_at(&path);
            assert!(library.remember_setting("tileSize", "200").unwrap());
            assert!(library.remember_setting("sort", "\"name-a-z\"").unwrap());
        }
        let settings = library_at(&path).settings().unwrap();
        assert_eq!(settings.len(), 2);
        assert_eq!(settings["tileSize"], "200");
        assert_eq!(settings["sort"], "\"name-a-z\"");
    }

    #[test]
    fn remembering_again_replaces_what_was_remembered() {
        let folder = tempfile::tempdir().unwrap();
        let library = library_at(&folder.path().join("index.db"));
        library.remember_setting("tileSize", "200").unwrap();
        library.remember_setting("tileSize", "96").unwrap();
        let settings = library.settings().unwrap();
        assert_eq!(settings.len(), 1);
        assert_eq!(settings["tileSize"], "96");
    }

    #[test]
    fn names_that_are_not_short_words_and_values_far_too_long_are_not_kept() {
        let folder = tempfile::tempdir().unwrap();
        let library = library_at(&folder.path().join("index.db"));
        assert!(!library.remember_setting("", "1").unwrap());
        assert!(!library.remember_setting("tile size", "1").unwrap());
        assert!(!library.remember_setting(&"a".repeat(41), "1").unwrap());
        let too_long = "x".repeat(LONGEST_VALUE + 1);
        assert!(
            !library
                .remember_setting("closedFolders", &too_long)
                .unwrap()
        );
        assert!(library.settings().unwrap().is_empty());
    }

    #[test]
    fn background_limits_start_gentle_and_are_still_there_next_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");
        let raised;
        let memory;
        {
            let library = library_at(&path);
            let pace = library.pace();
            assert_eq!(
                pace.processors(),
                crate::pace::gentle_processors(pace.max_processors())
            );
            assert!(pace.processors() <= 2);
            raised = pace.max_processors();
            assert!(
                library
                    .remember_setting("workProcessors", &raised.to_string())
                    .unwrap()
            );
            assert_eq!(pace.processors(), raised);
            memory = pace.max_memory_mb().to_string();
            assert!(library.remember_setting("workMemoryMb", &memory).unwrap());
            assert_eq!(pace.memory_mb(), pace.max_memory_mb());
            // A muddled value is kept as text but does not change the allowance.
            assert!(
                library
                    .remember_setting("workProcessors", "\"no\"")
                    .unwrap()
            );
            assert_eq!(pace.processors(), raised);
            assert!(
                library
                    .remember_setting("workProcessors", &raised.to_string())
                    .unwrap()
            );
        }
        let library = library_at(&path);
        assert_eq!(library.pace().processors(), raised);
        assert_eq!(library.pace().memory_mb().to_string(), memory);
    }

    #[test]
    fn no_limits_is_off_until_chosen_and_is_still_there_next_time() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("index.db");
        let processors;
        let memory;
        {
            let library = library_at(&path);
            assert!(!library.pace().unlimited());
            assert!(library.remember_setting("workUnlimited", "true").unwrap());
            assert!(library.pace().unlimited());
            processors = library.pace().processors();
            memory = library.pace().memory_mb();
            // A value that is not true or false is kept, and does not change it.
            assert!(
                library
                    .remember_setting("workUnlimited", "\"yes\"")
                    .unwrap()
            );
            assert!(library.pace().unlimited());
            assert!(library.remember_setting("workUnlimited", "true").unwrap());
        }
        let library = library_at(&path);
        assert!(library.pace().unlimited());
        assert_eq!(library.pace().processors(), processors);
        assert_eq!(library.pace().memory_mb(), memory);
        assert!(library.remember_setting("workUnlimited", "false").unwrap());
        drop(library);
        let library = library_at(&path);
        assert!(!library.pace().unlimited());
        assert_eq!(library.pace().processors(), processors);
        assert_eq!(library.pace().memory_mb(), memory);
    }
}
