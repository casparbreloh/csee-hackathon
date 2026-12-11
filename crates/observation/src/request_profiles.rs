use std::sync::{Arc, LazyLock};

use serde::Deserialize;

use crate::capture::{AppIdentity, Selection};

pub(crate) const BUNDLED: &str = include_str!("../profiles/purchase.v1.json");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestApp {
    Mail,
    Numbers,
    Finder,
}

#[derive(Clone, Debug)]
pub struct RequestProfiles(Arc<ProfileSet>);

#[derive(Debug, Deserialize)]
struct ProfileSet {
    version: u32,
    request_id: RequestId,
    mail: MailProfile,
    numbers: SelectionProfile,
    finder: FinderProfile,
}

#[derive(Debug, Deserialize)]
struct RequestId {
    prefix: String,
    digits: usize,
}

#[derive(Debug, Deserialize)]
struct MailProfile {
    bundle_ids: Vec<String>,
    subject_prefix: String,
}

#[derive(Debug, Deserialize)]
struct SelectionProfile {
    bundle_ids: Vec<String>,
    window_titles: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct FinderProfile {
    #[serde(flatten)]
    selection: SelectionProfile,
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
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let profiles: ProfileSet = serde_json::from_str(json)?;
        if profiles.version != 1 {
            return Err(serde::de::Error::custom(
                "unsupported request profile version",
            ));
        }
        Ok(Self(Arc::new(profiles)))
    }

    pub(crate) fn app(&self, app: &AppIdentity) -> Option<RequestApp> {
        let bundle = app.bundle_id.as_ref()?;
        let profiles = &self.0;
        if profiles.mail.bundle_ids.contains(bundle) {
            Some(RequestApp::Mail)
        } else if profiles.numbers.bundle_ids.contains(bundle) {
            Some(RequestApp::Numbers)
        } else if profiles.finder.selection.bundle_ids.contains(bundle) {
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
            .selection
            .window_titles
            .iter()
            .any(|allowed| allowed == title)
    }

    pub(crate) fn finder_id<'a>(&self, filename: &'a str) -> Option<&'a str> {
        self.valid_id(filename.strip_suffix(&self.0.finder.filename_suffix)?)
    }

    fn valid_id<'a>(&self, value: &'a str) -> Option<&'a str> {
        let digits = value.strip_prefix(&self.0.request_id.prefix)?;
        (digits.len() == self.0.request_id.digits
            && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then_some(value)
    }
}
