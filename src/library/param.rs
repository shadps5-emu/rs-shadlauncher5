use serde::Deserialize;
use std::collections::BTreeMap;

// Read: https://www.psdevwiki.com/ps5/Param.json
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Param {
    pub title_id: String,
    pub content_id: Option<String>,
    pub content_version: Option<String>,
    pub master_version: Option<String>,
    pub origin_content_version: Option<String>,
    pub target_content_version: Option<String>,
    pub required_system_software_version: Option<String>,
    pub sdk_version: Option<String>,
    pub version_file_uri: Option<String>,
    pub application_category_type: Option<u32>,
    pub application_drm_type: Option<String>,
    pub attribute: Option<u32>,
    pub attribute2: Option<u32>,
    pub attribute3: Option<u32>,
    pub concept_id: Option<String>,
    pub content_badge_type: Option<u32>,
    #[serde(default)]
    pub age_level: BTreeMap<String, u8>,
    pub localized_parameters: Option<LocalizedParameters>,
    pub addcont: Option<AddContent>,
    pub game_intent: Option<GameIntent>,
    pub pubtools: Option<PublishingTools>,
}

impl Param {
    const PS5_PRO: u32 = 0x0040_0000;
    const VR2_SUPPORTED: u32 = 0x0000_0400;
    const VR2_REQUIRED: u32 = 0x0000_0800;

    pub fn supports_pro(&self) -> bool {
        self.attribute3.unwrap_or_default() & Self::PS5_PRO != 0
    }

    pub fn supports_vr2(&self) -> bool {
        self.attribute3.unwrap_or_default() & (Self::VR2_SUPPORTED | Self::VR2_REQUIRED) != 0
    }

    pub fn title_name(&self) -> Option<&str> {
        let localized = self.localized_parameters.as_ref()?;
        localized
            .default_language
            .as_ref()
            .and_then(|locale| localized.titles.get(locale))
            .into_iter()
            .chain(localized.titles.get("en-US"))
            .chain(localized.titles.values())
            .map(|title| title.title_name.trim())
            .find(|name| !name.is_empty())
    }

    pub fn firmware(&self) -> Option<u32> {
        let version = self.required_system_software_version.as_deref()?.trim();
        let hex = version
            .strip_prefix("0x")
            .or_else(|| version.strip_prefix("0X"))?;
        // The title table stores the leading four bytes of the firmware version.
        let version = u64::from_str_radix(hex, 16).ok()?;
        Some((version >> 32) as u32)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalizedParameters {
    pub default_language: Option<String>,
    #[serde(flatten)]
    pub titles: BTreeMap<String, LocalizedTitle>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalizedTitle {
    pub title_name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddContent {
    #[serde(default)]
    pub service_id_for_sharing: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameIntent {
    #[serde(default)]
    pub permitted_intents: Vec<PermittedIntent>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermittedIntent {
    pub intent_type: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishingTools {
    pub creation_date: Option<String>,
    pub submission: Option<bool>,
    pub tool_version: Option<String>,
}
