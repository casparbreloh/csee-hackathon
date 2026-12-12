use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::{Arc, LazyLock},
};

use serde::{Deserialize, Serialize};

use crate::capture::{AppIdentity, Selection};

const BUNDLED: &str = include_str!("../profiles/purchase.v1.json");
const MAX_PROFILE_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestApp {
    Mail,
    Numbers,
    Finder,
}

#[derive(Clone, Debug)]
pub struct RequestProfiles(Arc<ProfileSet>);

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ProfileSet {
    version: u32,
    request_id: RequestId,
    mail: MailProfile,
    numbers: NumbersProfile,
    finder: FinderProfile,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RequestId {
    prefix: String,
    digits: u32,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MailProfile {
    bundle_ids: Vec<String>,
    window_subrole: String,
    subject_prefix: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct NumbersProfile {
    bundle_ids: Vec<String>,
    window_titles: Vec<String>,
    focus_role: String,
    parent_role: String,
    summary_role: String,
    summary_child_role: String,
    summary_label: String,
    summary_label_index: u8,
    summary_value_index: u8,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FinderProfile {
    bundle_ids: Vec<String>,
    window_titles: Vec<String>,
    focus_role: String,
    selected_rows_attribute: String,
    selected_cells_attribute: String,
    filename_role: String,
    filename_suffix: String,
}

impl Default for RequestProfiles {
    fn default() -> Self {
        static PROFILES: LazyLock<RequestProfiles> = LazyLock::new(|| {
            RequestProfiles::from_json(BUNDLED).expect("valid bundled request profiles")
        });
        PROFILES.clone()
    }
}

impl RequestProfiles {
    pub fn load(path: &Path) -> io::Result<Self> {
        let mut json = String::new();
        File::open(path)
            .and_then(|file| {
                file.take((MAX_PROFILE_BYTES + 1) as u64)
                    .read_to_string(&mut json)
            })
            .map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "cannot read request profiles at {}: {error}",
                        path.display()
                    ),
                )
            })?;
        Self::from_json(&json).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid request profiles at {}: {error}", path.display()),
            )
        })
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        use serde::de::Error;

        if json.len() > MAX_PROFILE_BYTES {
            return Err(Error::custom("request profiles must not exceed 64 KiB"));
        }
        let profiles: ProfileSet = serde_json::from_str(json)?;
        if profiles.version != 1 {
            return Err(Error::custom(format_args!(
                "unsupported request profile version {}; expected version 1",
                profiles.version
            )));
        }
        if profiles.request_id.digits == 0 {
            return Err(Error::custom("request_id.digits must be positive"));
        }
        let numbers = &profiles.numbers;
        if !matches!(
            (numbers.summary_label_index, numbers.summary_value_index),
            (0, 1) | (1, 0)
        ) {
            return Err(Error::custom(
                "numbers.summary_label_index and numbers.summary_value_index must be distinct indices 0 and 1",
            ));
        }
        let finder = &profiles.finder;
        let mail = &profiles.mail;
        for (field, values) in [
            ("mail.bundle_ids", &mail.bundle_ids),
            ("numbers.bundle_ids", &numbers.bundle_ids),
            ("finder.bundle_ids", &finder.bundle_ids),
            ("numbers.window_titles", &numbers.window_titles),
            ("finder.window_titles", &finder.window_titles),
        ] {
            if values.is_empty() || values.iter().any(|value| value.trim().is_empty()) {
                return Err(Error::custom(format_args!(
                    "{field} must list nonblank selectors"
                )));
            }
        }
        for (field, value) in [
            ("mail.window_subrole", &mail.window_subrole),
            ("numbers.focus_role", &numbers.focus_role),
            ("numbers.parent_role", &numbers.parent_role),
            ("numbers.summary_role", &numbers.summary_role),
            ("numbers.summary_child_role", &numbers.summary_child_role),
            ("numbers.summary_label", &numbers.summary_label),
            ("finder.focus_role", &finder.focus_role),
            (
                "finder.selected_rows_attribute",
                &finder.selected_rows_attribute,
            ),
            (
                "finder.selected_cells_attribute",
                &finder.selected_cells_attribute,
            ),
            ("finder.filename_role", &finder.filename_role),
        ] {
            if value.trim().is_empty() {
                return Err(Error::custom(format_args!("{field} must not be blank")));
            }
        }
        if numbers
            .bundle_ids
            .iter()
            .any(|id| mail.bundle_ids.contains(id) || finder.bundle_ids.contains(id))
            || finder
                .bundle_ids
                .iter()
                .any(|id| mail.bundle_ids.contains(id))
        {
            return Err(Error::custom(
                "a bundle ID must not appear in multiple app profiles",
            ));
        }
        Ok(Self(Arc::new(profiles)))
    }

    pub(crate) fn replay_snapshot(&self) -> serde_json::Value {
        serde_json::to_value(self.0.as_ref()).expect("serializable request profiles")
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn native_json(&self) -> String {
        serde_json::to_string(self.0.as_ref()).expect("serializable request profiles")
    }

    pub(crate) fn app(&self, app: &AppIdentity) -> Option<RequestApp> {
        let bundle = app.bundle_id.as_ref()?;
        let profiles = &self.0;
        if profiles.mail.bundle_ids.contains(bundle) {
            Some(RequestApp::Mail)
        } else if profiles.numbers.bundle_ids.contains(bundle) {
            Some(RequestApp::Numbers)
        } else if profiles.finder.bundle_ids.contains(bundle) {
            Some(RequestApp::Finder)
        } else {
            None
        }
    }

    pub(crate) fn mail_id<'a>(&self, title: &'a str) -> Option<&'a str> {
        self.valid_id(title.strip_prefix(&self.0.mail.subject_prefix)?)
    }

    pub(crate) fn numbers_window(&self, title: &str) -> bool {
        self.0
            .numbers
            .window_titles
            .iter()
            .any(|allowed| allowed == title)
    }

    pub(crate) fn numbers_id<'a>(&self, selection: &'a Selection) -> Option<&'a str> {
        let Selection::Selected(value) = selection else {
            return None;
        };
        self.valid_id(value)
    }

    pub(crate) fn finder_window(&self, title: &str) -> bool {
        self.0
            .finder
            .window_titles
            .iter()
            .any(|allowed| allowed == title)
    }

    pub(crate) fn finder_id<'a>(&self, filename: &'a str) -> Option<&'a str> {
        self.valid_id(filename.strip_suffix(&self.0.finder.filename_suffix)?)
    }

    fn valid_id<'a>(&self, value: &'a str) -> Option<&'a str> {
        let digits = value.strip_prefix(&self.0.request_id.prefix)?;
        (digits.len() == self.0.request_id.digits as usize
            && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(value)
    }
}
