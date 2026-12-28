//! Message components: buttons, menus, forms, and the layouts of "components v2".

use crate::{ChannelKind, Emoji, Snowflake, entity::null_default};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

macro_rules! components {
    ($($(#[$m:meta])* $name:ident = $code:literal { $($(#[$fm:meta])* $f:ident: $t:ty),* $(,)? })+) => {
        $(
            $(#[$m])*
            #[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
            #[serde(default)]
            pub struct $name { $($(#[$fm])* #[serde(deserialize_with = "null_default")] pub $f: $t),* }
        )+

        /// One component. Reading never fails: what is not understood is kept as it came.
        #[derive(Clone, PartialEq, Debug)]
        pub enum Component { $($(#[$m])* $name($name),)+ Unknown(Value) }

        impl Component {
            /// Its number on the wire, as `Rest::use_component` wants it. 0 when unknown.
            pub const fn kind(&self) -> u8 {
                match self { $(Self::$name(_) => $code,)+ Self::Unknown(_) => 0 }
            }
        }

        impl Serialize for Component {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                #[derive(Serialize)]
                struct Tagged<'a, T> { #[serde(rename = "type")] kind: u8, #[serde(flatten)] data: &'a T }
                match self {
                    $(Self::$name(data) => Tagged { kind: $code, data }.serialize(s),)+
                    Self::Unknown(value) => value.serialize(s),
                }
            }
        }

        impl<'de> Deserialize<'de> for Component {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let value = Value::deserialize(d)?;
                Ok(match value["type"].as_u64() {
                    $(Some($code) => $name::deserialize(&value).map_or_else(|_| Self::Unknown(value), Self::$name),)+
                    _ => Self::Unknown(value),
                })
            }
        }
    };
}

/// Options that are on unless the application says otherwise.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Yes(pub bool);

impl Default for Yes {
    fn default() -> Self {
        Self(true)
    }
}

/// How many choices a menu takes, 1 unless told otherwise.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Count(pub u32);

impl Default for Count {
    fn default() -> Self {
        Self(1)
    }
}

components! {
    ActionRow = 1 { components: Vec<Component> }

    Button = 2 {
        /// 1 primary, 2 secondary, 3 success, 4 danger, 5 link to `url`, 6 purchase.
        style: u8,
        label: Option<String>,
        emoji: Option<Emoji>,
        custom_id: Option<String>,
        url: Option<String>,
        disabled: bool,
    }

    StringSelect = 3 {
        custom_id: String,
        options: Vec<SelectOption>,
        placeholder: Option<String>,
        min_values: Count,
        max_values: Count,
        /// In forms.
        required: Yes,
        disabled: bool,
    }

    /// In forms only.
    TextInput = 4 {
        custom_id: String,
        /// 1 for one line, 2 for several.
        style: u8,
        label: Option<String>,
        min_length: Option<u32>,
        max_length: Option<u32>,
        required: Yes,
        value: Option<String>,
        placeholder: Option<String>,
    }

    UserSelect = 5 {
        custom_id: String,
        placeholder: Option<String>,
        default_values: Vec<SelectDefault>,
        min_values: Count,
        max_values: Count,
        required: Yes,
        disabled: bool,
    }

    RoleSelect = 6 {
        custom_id: String,
        placeholder: Option<String>,
        default_values: Vec<SelectDefault>,
        min_values: Count,
        max_values: Count,
        required: Yes,
        disabled: bool,
    }

    /// People and roles.
    MentionableSelect = 7 {
        custom_id: String,
        placeholder: Option<String>,
        default_values: Vec<SelectDefault>,
        min_values: Count,
        max_values: Count,
        required: Yes,
        disabled: bool,
    }

    ChannelSelect = 8 {
        custom_id: String,
        /// Every kind when empty.
        channel_types: Vec<ChannelKind>,
        placeholder: Option<String>,
        default_values: Vec<SelectDefault>,
        min_values: Count,
        max_values: Count,
        required: Yes,
        disabled: bool,
    }

    /// Texts next to a picture or a button.
    Section = 9 { components: Vec<Component>, accessory: Option<Box<Component>> }

    /// Markdown, displayed as the content of a message.
    TextDisplay = 10 { content: String }

    Thumbnail = 11 { media: Media, description: Option<String>, spoiler: bool }

    MediaGallery = 12 { items: Vec<GalleryItem> }

    /// `file.attachment_id` designates one of the message's attachments.
    FileDisplay = 13 { file: Media, spoiler: bool, name: Option<String>, size: Option<u64> }

    Separator = 14 {
        divider: Yes,
        /// 1 small, 2 large.
        spacing: Count,
    }

    Container = 17 { components: Vec<Component>, accent_color: Option<u32>, spoiler: bool }

    /// A field of a form, with its name.
    Label = 18 { label: String, description: Option<String>, component: Option<Box<Component>> }

    FileUpload = 19 { custom_id: String, min_values: Count, max_values: Count, required: Yes }

    RadioGroup = 21 { custom_id: String, options: Vec<SelectOption>, required: Yes }

    CheckboxGroup = 22 {
        custom_id: String,
        options: Vec<SelectOption>,
        min_values: Option<u32>,
        max_values: Option<u32>,
        required: Yes,
    }

    Checkbox = 23 { custom_id: String, default: bool }
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectOption {
    pub label: String,
    pub value: String,
    pub description: Option<String>,
    pub emoji: Option<Emoji>,
    #[serde(deserialize_with = "null_default")]
    pub default: bool,
}

/// Something chosen in advance.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SelectDefault {
    pub id: Snowflake,
    /// `user`, `role` or `channel`.
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Media {
    pub url: String,
    pub proxy_url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub content_type: Option<String>,
    pub attachment_id: Option<Snowflake>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GalleryItem {
    pub media: Media,
    pub description: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub spoiler: bool,
}

impl Component {
    /// What it contains, in display order.
    pub fn children(&self) -> impl Iterator<Item = &Component> {
        let (list, one) = match self {
            Self::ActionRow(ActionRow { components }) | Self::Container(Container { components, .. }) => {
                (components.as_slice(), None)
            }
            Self::Section(s) => (s.components.as_slice(), s.accessory.as_deref()),
            Self::Label(l) => (&[][..], l.component.as_deref()),
            _ => (&[][..], None),
        };
        list.iter().chain(one)
    }

    /// The name its application gave it, for those the user acts on.
    pub fn custom_id(&self) -> Option<&str> {
        Some(match self {
            Self::Button(c) => return c.custom_id.as_deref(),
            Self::StringSelect(c) => &c.custom_id,
            Self::TextInput(c) => &c.custom_id,
            Self::UserSelect(c) => &c.custom_id,
            Self::RoleSelect(c) => &c.custom_id,
            Self::MentionableSelect(c) => &c.custom_id,
            Self::ChannelSelect(c) => &c.custom_id,
            Self::FileUpload(c) => &c.custom_id,
            Self::RadioGroup(c) => &c.custom_id,
            Self::CheckboxGroup(c) => &c.custom_id,
            Self::Checkbox(c) => &c.custom_id,
            _ => return None,
        })
    }

    /// The one named `custom_id`, itself or somewhere inside.
    pub fn find(&self, custom_id: &str) -> Option<&Component> {
        if self.custom_id() == Some(custom_id) {
            return Some(self);
        }
        self.children().find_map(|c| c.find(custom_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(value: Value) -> Component {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn rows_and_their_defaults() {
        let row = read(json!({"type": 1, "components": [
            {"type": 2, "style": 1, "label": "Go", "custom_id": "go", "disabled": null},
            {"type": 3, "custom_id": "pick", "options": [{"label": "A", "value": "a"}], "max_values": 3},
        ]}));
        let Some(Component::Button(button)) = row.find("go") else { panic!("{row:?}") };
        assert_eq!((button.label.as_deref(), button.disabled), (Some("Go"), false));
        let Some(select @ Component::StringSelect(menu)) = row.find("pick") else { panic!("{row:?}") };
        assert_eq!((select.kind(), menu.min_values.0, menu.max_values.0, menu.required.0), (3, 1, 3, true));
        assert!(row.find("nope").is_none());
    }

    #[test]
    fn layouts_nest_and_tolerate_what_is_new() {
        let source = json!({"type": 17, "accent_color": 5, "components": [
            {"type": 9, "components": [{"type": 10, "content": "**hi**"}], "accessory": {"type": 2, "style": 2, "custom_id": "x"}},
            {"type": 12, "items": [{"media": {"url": "https://a/b.png"}}]},
            {"type": 14, "divider": false, "spacing": 2},
            {"type": 99, "shape": {"never": "seen"}},
            // Known, but not in a form we understand.
            {"type": 10, "content": {"odd": 1}},
        ]});
        let container = read(source.clone());
        let kinds: Vec<_> = container.children().map(Component::kind).collect();
        assert_eq!(kinds, [9, 12, 14, 0, 0]);
        assert_eq!(container.find("x").unwrap().kind(), 2);
        let written = serde_json::to_value(&container).unwrap();
        assert_eq!(written["components"][3], source["components"][3], "kept as it came");
        assert_eq!(read(written), container);
    }
}
