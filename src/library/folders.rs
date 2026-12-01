use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Folder {
    pub name: String,
    pub titles: Vec<String>, // Title serials
}

impl Folder {
    pub fn new(name: String) -> Self {
        Self {
            name,
            titles: Vec::new(),
        }
    }

    pub fn contains_title(&self, serial: &str) -> bool {
        self.titles.iter().any(|title| title == serial)
    }

    pub fn add_title(&mut self, serial: &str) -> bool {
        if self.contains_title(serial) {
            return false;
        }
        self.titles.push(serial.to_owned());
        true
    }

    pub fn remove_title(&mut self, serial: &str) -> bool {
        let original_count = self.titles.len();
        self.titles.retain(|title| title != serial);
        self.titles.len() != original_count
    }
}
