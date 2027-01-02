use crate::{Endpoints, rest::encode};
use turbocord_model::{
    Attachment, AvatarDecoration, Channel, Emoji, Guild, Member, Nameplate, Role, ScheduledEvent, Snowflake, Sticker,
    StickerFormat, User,
};
use url::Url;

/// Builds the addresses of images. Never request them with a token.
///
/// `size` is the wanted width in physical pixels, rounded up to what servers
/// accept. Self-hosted servers often ignore it: be ready to scale down.
#[derive(Clone, Debug)]
pub struct Cdn {
    base: String,
    official: bool,
    resize: bool,
}

impl Cdn {
    pub(crate) fn new(endpoints: &Endpoints) -> Self {
        Self {
            base: endpoints.cdn.as_str().trim_end_matches('/').to_owned(),
            official: endpoints.quirks.official,
            resize: endpoints.quirks.cdn_resize,
        }
    }

    /// The user's avatar, or the default one. `animate` only matters for animated avatars.
    pub fn avatar(&self, user: &User, size: u32, animate: bool) -> String {
        match &user.avatar {
            Some(hash) => self.image(&format!("avatars/{}/{hash}", user.id), hash, size, animate),
            None => self.default_avatar(user),
        }
    }

    /// The avatar chosen for one guild, if there is one.
    pub fn member_avatar(&self, guild: Snowflake, member: &Member, size: u32, animate: bool) -> Option<String> {
        let (hash, user) = (member.avatar.as_ref()?, member.id()?);
        Some(self.image(&format!("guilds/{guild}/users/{user}/avatars/{hash}"), hash, size, animate))
    }

    pub fn default_avatar(&self, user: &User) -> String {
        let legacy = user.discriminator.as_deref().and_then(|d| d.parse::<u64>().ok()).filter(|d| *d != 0);
        let index = legacy.map_or((user.id.0 >> 22) % 6, |d| d % 5);
        format!("{}/embed/avatars/{index}.png", self.base)
    }

    /// The picture around an avatar. Official Discord keeps them moving unless told otherwise.
    pub fn avatar_decoration(&self, decoration: &AvatarDecoration, size: u32, animate: bool) -> String {
        let asset = encode(&decoration.asset);
        format!("{}&passthrough={animate}", self.sized(&format!("avatar-decoration-presets/{asset}.png"), size))
    }

    /// The still picture of a nameplate, made for a dark or a light ground alike.
    pub fn nameplate(&self, nameplate: &Nameplate) -> Option<String> {
        let parts: Vec<_> = nameplate.asset.split('/').filter(|p| !p.is_empty()).map(encode).collect();
        let sane = !parts.is_empty() && !parts.iter().any(|p| p == "." || p == "..");
        sane.then(|| format!("{}/assets/collectibles/{}/static.png", self.base, parts.join("/")))
    }

    /// The little picture of a guild tag.
    pub fn tag_badge(&self, guild: Snowflake, badge: &str, size: u32) -> String {
        self.sized(&format!("guild-tag-badges/{guild}/{}.{}", encode(badge), self.still()), size)
    }

    pub fn user_banner(&self, user: Snowflake, hash: &str, size: u32, animate: bool) -> String {
        self.image(&format!("banners/{user}/{hash}"), hash, size, animate)
    }

    pub fn guild_icon(&self, guild: &Guild, size: u32, animate: bool) -> Option<String> {
        let hash = guild.icon.as_ref()?;
        Some(self.image(&format!("icons/{}/{hash}", guild.id), hash, size, animate))
    }

    pub fn guild_banner(&self, guild: &Guild, size: u32, animate: bool) -> Option<String> {
        let hash = guild.banner.as_ref()?;
        Some(self.image(&format!("banners/{}/{hash}", guild.id), hash, size, animate))
    }

    /// The icon of a group conversation.
    pub fn channel_icon(&self, channel: &Channel, size: u32) -> Option<String> {
        let hash = channel.icon.as_ref()?;
        Some(self.image(&format!("channel-icons/{}/{hash}", channel.id), hash, size, false))
    }

    pub fn role_icon(&self, role: &Role, size: u32) -> Option<String> {
        let hash = role.icon.as_ref()?;
        Some(self.image(&format!("role-icons/{}/{hash}", role.id), hash, size, false))
    }

    pub fn application_icon(&self, application: Snowflake, hash: &str, size: u32) -> String {
        self.image(&format!("app-icons/{application}/{hash}"), hash, size, false)
    }

    /// The picture of a scheduled event.
    pub fn event_image(&self, event: &ScheduledEvent, size: u32) -> Option<String> {
        let hash = event.image.as_ref()?;
        Some(self.image(&format!("guild-events/{}/{hash}", event.id), hash, size, false))
    }

    /// `None` for a Unicode emoji, which is not an image.
    pub fn emoji(&self, emoji: &Emoji, size: u32, animate: bool) -> Option<String> {
        let id = emoji.id?;
        let extension = if emoji.animated && animate { "gif" } else { self.still() };
        Some(self.sized(&format!("emojis/{id}.{extension}"), size))
    }

    /// The file of a sound of the soundboard, MP3 or OGG.
    pub fn sound(&self, sound: Snowflake) -> String {
        format!("{}/soundboard-sounds/{sound}", self.base)
    }

    /// Lottie stickers are JSON animations, everything else is an image.
    pub fn sticker(&self, sticker: &Sticker) -> String {
        let extension = match sticker.format_type {
            StickerFormat::Gif => "gif",
            StickerFormat::Lottie => "json",
            _ => "png",
        };
        // Discord serves these from its other media host only.
        let base = if self.official && sticker.format_type == StickerFormat::Gif {
            "https://media.discordapp.net"
        } else {
            &self.base
        };
        format!("{base}/stickers/{}.{extension}", sticker.id)
    }

    /// An attached image scaled down by the server when it can, the original otherwise.
    pub fn attachment(&self, file: &Attachment, width: u32, height: u32) -> String {
        let smaller = file.width.is_some_and(|w| w > width) || file.height.is_some_and(|h| h > height);
        if self.resize
            && smaller
            && let Ok(mut url) = Url::parse(&file.proxy_url)
        {
            // Appended: the address already carries its signature.
            url.query_pairs_mut()
                .append_pair("width", &width.to_string())
                .append_pair("height", &height.to_string())
                .append_pair("format", "webp");
            return url.into();
        }
        file.url.clone()
    }

    fn still(&self) -> &'static str {
        // Servers that do not convert are only sure to answer the common format.
        if self.resize { "webp" } else { "png" }
    }

    fn image(&self, path: &str, hash: &str, size: u32, animate: bool) -> String {
        let extension = if animate && hash.starts_with("a_") { "gif" } else { self.still() };
        self.sized(&format!("{path}.{extension}"), size)
    }

    fn sized(&self, path: &str, size: u32) -> String {
        format!("{}/{path}?size={}", self.base, size.clamp(16, 4096).next_power_of_two())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatars() {
        let cdn = Endpoints::discord().cdn();
        let mut user = User { id: Snowflake(852892297661906993), avatar: Some("a_9d5".into()), ..Default::default() };
        let base = "https://cdn.discordapp.com/avatars/852892297661906993/a_9d5";
        assert_eq!(cdn.avatar(&user, 40, false), format!("{base}.webp?size=64"));
        assert_eq!(cdn.avatar(&user, 128, true), format!("{base}.gif?size=128"));
        user.avatar = None;
        let index = (852892297661906993u64 >> 22) % 6;
        assert_eq!(cdn.avatar(&user, 40, true), format!("https://cdn.discordapp.com/embed/avatars/{index}.png"));
        user.discriminator = Some("1337".into());
        assert!(cdn.avatar(&user, 40, true).ends_with("/embed/avatars/2.png"));
    }

    #[test]
    fn what_people_show_with_their_name() {
        let cdn = Endpoints::discord().cdn();
        let base = "https://cdn.discordapp.com";
        let decoration = AvatarDecoration { asset: "a_fed".into(), ..Default::default() };
        let still = format!("{base}/avatar-decoration-presets/a_fed.png?size=128&passthrough=false");
        assert_eq!(cdn.avatar_decoration(&decoration, 96, false), still);
        assert!(cdn.avatar_decoration(&decoration, 96, true).ends_with("&passthrough=true"));
        let plate = |asset: &str| cdn.nameplate(&Nameplate { asset: asset.into(), ..Default::default() });
        let expected = format!("{base}/assets/collectibles/nameplates/angel/static.png");
        assert_eq!(plate("nameplates/angel/").as_deref(), Some(expected.as_str()));
        // Where a picture is asked for is not up to what someone wears.
        assert_eq!((plate("../../secret"), plate("")), (None, None));
        assert_eq!(cdn.tag_badge(Snowflake(9), "abc", 16), format!("{base}/guild-tag-badges/9/abc.webp?size=16"));
        assert!(cdn.tag_badge(Snowflake(9), "../x", 16).contains("/9/..%2Fx.webp"));
    }

    #[test]
    fn attachments_keep_their_signature() {
        let file = Attachment {
            url: "https://cdn/a.png?ex=1&hm=2".into(),
            proxy_url: "https://media/a.png?ex=1&hm=2".into(),
            width: Some(4000),
            height: Some(10),
            ..Default::default()
        };
        let mut endpoints = Endpoints::discord();
        assert_eq!(
            endpoints.cdn().attachment(&file, 400, 300),
            "https://media/a.png?ex=1&hm=2&width=400&height=300&format=webp"
        );
        assert_eq!(endpoints.cdn().attachment(&file, 4000, 300), file.url);
        endpoints.quirks.cdn_resize = false;
        assert_eq!(endpoints.cdn().attachment(&file, 400, 300), file.url);
    }
}
