//! What people show with their name, strangers who write, someone ignored and super
//! reactions, for the pretend server of `demo bots`. Every picture is drawn here.

use image::{Rgba, RgbaImage};
use serde_json::{Value, json};

pub const CHANNEL: u64 = 14;
const LOUNGE: &str = "15";
const ANA: &str = "2";
const OMAR: &str = "3";
const ZOE: &str = "4";
const STRANGER: &str = "30";
const SPAMMER: &str = "31";
/// The private conversations: with Ana, with a stranger, and some spam.
const WITH_ANA: u64 = 20;
const REQUEST: u64 = 21;
const SPAM: u64 = 22;
/// Warm colours, as a server would find them in a flame.
const FLAME: [&str; 3] = ["#f0ca59", "#e0703f", "#d8432f"];

pub fn name(id: &str) -> Option<&'static str> {
    Some(match id {
        ZOE => "zoe",
        STRANGER => "someone_new",
        SPAMMER => "free-gifts-here",
        _ => return None,
    })
}

/// Adds to someone what they wear.
pub fn dress(mut user: Value, guild: &str) -> Value {
    let tag = |guild: &str, tag: &str, badge: &str| {
        json!({ "identity_guild_id": guild, "identity_enabled": true, "tag": tag, "badge": badge })
    };
    let decoration = |asset: &str| json!({ "asset": asset, "sku_id": "1", "expires_at": null });
    let nameplate = |palette: &str| {
        json!({ "nameplate": { "asset": format!("nameplates/{palette}/"), "palette": palette, "label": "", "sku_id": "2" } })
    };
    let worn = match user["id"].as_str().unwrap_or_default() {
        "1" => json!({ "primary_guild": tag(guild, "LAB", "1") }),
        ANA => json!({ "global_name": "Ana", "primary_guild": tag("99", "HEAT", "2"),
            "avatar_decoration_data": decoration("a_beads"), "collectibles": nameplate("sky") }),
        OMAR => json!({ "global_name": "Omar", "primary_guild": tag(guild, "LAB", "1"),
            "avatar_decoration_data": decoration("leaves") }),
        ZOE => json!({ "global_name": "Zoé", "collectibles": nameplate("bubble_gum") }),
        STRANGER => json!({ "global_name": "Someone New", "primary_guild": tag("98", "WIND", "3") }),
        _ => json!({}),
    };
    for (key, value) in worn.as_object().into_iter().flatten() {
        user[key] = value.clone();
    }
    user
}

fn extend(list: &mut Value, more: impl IntoIterator<Item = Value>) {
    list.as_array_mut().expect("a list").extend(more);
}

/// What the guild has besides, for its members to show.
pub fn furnish(ready: &mut Value, user: impl Fn(&str) -> Value, last: impl Fn(u64) -> Value) {
    let guild = &mut ready["guilds"][0];
    guild["features"] = json!(["GUILD_TAGS", "ENHANCED_ROLE_COLORS"]);
    guild["profile"] = json!({ "tag": "LAB", "badge": "1" });
    let role = |id: &str, name: &str, first: u32, second: u32, third: Option<u32>| {
        json!({ "id": id, "name": name, "color": first, "permissions": "0", "position": 3, "hoist": true,
            "colors": { "primary_color": first, "secondary_color": second, "tertiary_color": third } })
    };
    extend(
        &mut guild["roles"],
        [
            role("22", "Sunset", 0xFF5FA2, 0xFFC24D, None),
            role("23", "Crystal", 11_127_295, 16_759_788, Some(16_761_760)),
        ],
    );
    extend(
        &mut guild["channels"],
        [
            json!({ "id": CHANNEL.to_string(), "type": 0, "name": "people", "position": CHANNEL, "last_message_id": last(CHANNEL) }),
            json!({ "id": LOUNGE, "type": 2, "name": "Lounge", "position": 1 }),
        ],
    );
    let here = |id: &str| json!({ "user_id": id, "channel_id": LOUNGE, "session_id": id });
    guild["voice_states"] = json!([here(ANA), here(OMAR), here(ZOE)]);
    for member in ready["merged_members"][0].as_array_mut().into_iter().flatten() {
        if member["user_id"] == OMAR {
            member["roles"] = json!(["22"]);
        }
    }
    extend(&mut ready["merged_members"][0], [json!({ "user_id": ZOE, "roles": ["23"] })]);
    extend(&mut ready["users"], [ZOE, STRANGER, SPAMMER].map(&user));
    let private = |id: u64, with: &str, request: bool, spam: bool| {
        json!({ "id": id.to_string(), "type": 1, "recipient_ids": [with], "last_message_id": last(id),
            "is_message_request": request, "is_spam": spam })
    };
    ready["private_channels"] = json!([
        private(WITH_ANA, ANA, false, false),
        private(REQUEST, STRANGER, true, false),
        private(SPAM, SPAMMER, false, true),
    ]);
    ready["relationships"] = json!([{ "id": ANA, "type": 1, "user_ignored": false }]);
    ready["presences"] = json!([presence(ANA), presence(OMAR), presence(ZOE)]);
}

fn presence(id: &str) -> Value {
    json!({ "user_id": id, "user": { "id": id }, "status": "online", "activities": [] })
}

pub fn history() -> Vec<(u64, &'static str, Value)> {
    let reaction = |emoji: &str, normal: u32, burst: u32, mine: bool| {
        let colors = if burst > 0 { json!(FLAME) } else { json!([]) };
        json!({ "emoji": { "name": emoji }, "count": normal + burst, "me": mine, "me_burst": false,
            "count_details": { "normal": normal, "burst": burst }, "burst_colors": colors })
    };
    vec![
        (CHANNEL, ANA, json!({ "content": "My tag is that of another server, and there are beads around my picture." })),
        (
            CHANNEL,
            OMAR,
            json!({ "content": "Two colours for my name, from one end to the other.",
                "reactions": [reaction("🔥", 2, 3, true), reaction("👍", 4, 0, false)] }),
        ),
        (CHANNEL, ZOE, json!({ "content": "And three for mine." })),
        (CHANNEL, "1", json!({ "content": "Mine is the tag of this server." })),
        (WITH_ANA, ANA, json!({ "content": "Hello! Nobody else reads this." })),
        (REQUEST, STRANGER, json!({ "content": "Hi, we met at the conference. Do you still have the slides?" })),
        (SPAM, SPAMMER, json!({ "content": "You have won, click quickly" })),
    ]
}

/// The list of members of the guild, as the gateway sends it once asked.
pub fn members(guild: &str, user: impl Fn(&str) -> Value) -> Value {
    let member = |id: &str, role: &str| {
        json!({ "member": { "user": user(id), "roles": [role], "presence": presence(id) } })
    };
    let group = |id: &str, count: u32| json!({ "group": { "id": id, "count": count } });
    let groups = json!([{ "id": "22", "count": 1 }, { "id": "23", "count": 1 }, { "id": "online", "count": 2 }]);
    json!({ "guild_id": guild, "id": "everyone", "member_count": 5, "online_count": 4, "groups": groups, "ops": [{
        "op": "SYNC", "range": [0, 99], "items": [
            group("22", 1), member(OMAR, "22"), group("23", 1), member(ZOE, "23"),
            group("online", 2), member(ANA, "21"), member("1", "20"),
        ] }] })
}

/// An answer, and what the gateway says.
type Changed = (Value, Vec<(&'static str, Value)>);

pub fn change(
    method: &str,
    path: &[&str],
    query: &str,
    body: &Value,
    user: impl Fn(&str) -> Value,
) -> Option<Changed> {
    let reaction = |channel: &str, message: &str, emoji: &str, burst: bool| {
        let colors = if burst { json!(FLAME) } else { json!([]) };
        json!({ "user_id": "1", "channel_id": channel, "message_id": message, "type": u8::from(burst),
            "emoji": { "name": decoded(emoji) }, "burst_colors": colors })
    };
    Some(match (method, path) {
        ("PUT", ["channels", channel, "messages", message, "reactions", emoji, "@me"]) => {
            let told = reaction(channel, message, emoji, query.contains("type=1"));
            (Value::Null, vec![("MESSAGE_REACTION_ADD", told)])
        }
        ("DELETE", ["channels", channel, "messages", message, "reactions", emoji, rest @ ..]) => {
            let told = reaction(channel, message, emoji, rest.first() == Some(&"1"));
            (Value::Null, vec![("MESSAGE_REACTION_REMOVE", told)])
        }
        ("PUT", ["channels", channel, "recipients", "@me"]) => {
            let with = if *channel == SPAM.to_string() { SPAMMER } else { STRANGER };
            let now = json!({ "id": channel, "type": 1, "recipients": [user(with)],
                "is_message_request": false, "is_spam": false });
            (now.clone(), vec![("CHANNEL_UPDATE", now)])
        }
        ("DELETE", ["channels", channel, "recipients", "@me"]) => {
            let gone = json!({ "id": channel, "type": 1 });
            (gone.clone(), vec![("CHANNEL_DELETE", gone)])
        }
        ("PUT" | "DELETE", ["users", "@me", "relationships", id, "ignore"]) => {
            let kind = u8::from(*id == ANA);
            let now = json!({ "id": id, "type": kind, "user": user(id), "user_ignored": method == "PUT" });
            let name = if method == "PUT" || kind == 1 { "RELATIONSHIP_ADD" } else { "RELATIONSHIP_REMOVE" };
            (Value::Null, vec![(name, now)])
        }
        ("PUT", ["users", "@me", "clan"]) => {
            let mut me = user("1");
            if body["identity_enabled"] != true {
                me["primary_guild"] = Value::Null;
            }
            (me.clone(), vec![("USER_UPDATE", me)])
        }
        _ => return None,
    })
}

/// From its percent-encoded form.
fn decoded(text: &str) -> String {
    let (mut bytes, mut rest) = (Vec::new(), text.bytes());
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => {
                let digits: Vec<u8> = rest.by_ref().take(2).collect();
                u8::from_str_radix(&String::from_utf8_lossy(&digits), 16).unwrap_or_default()
            }
            byte => byte,
        });
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

// ---- Pictures ---------------------------------------------------------------

/// What people wear, by the address that the client builds.
pub fn picture(path: &str, query: &str) -> Option<Vec<u8>> {
    if let Some(asset) = path.strip_prefix("/avatar-decoration-presets/") {
        let count = if asset.starts_with("a_") && !query.contains("passthrough=false") { 24 } else { 1 };
        return Some(encoded(&(0..count).map(|i| around(asset, i as f32 / 24.0)).collect::<Vec<_>>()));
    }
    if let Some(asset) = path.strip_prefix("/assets/collectibles/nameplates/") {
        return Some(encoded(&[plate(asset)]));
    }
    let badge = path.strip_prefix("/guild-tag-badges/")?.split('/').nth(1)?;
    Some(encoded(&[badge_of(badge.split('.').next()?.parse().unwrap_or(0))]))
}

/// A PNG, which moves when there are several frames.
fn encoded(frames: &[RgbaImage]) -> Vec<u8> {
    let (width, height) = frames[0].dimensions();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if frames.len() > 1 {
        encoder.set_animated(frames.len() as u32, 0).expect("several frames");
        encoder.set_frame_delay(1, 12).expect("a delay");
    }
    let mut writer = encoder.write_header().expect("writing to memory");
    for frame in frames {
        writer.write_image_data(frame.as_raw()).expect("writing to memory");
    }
    writer.finish().expect("writing to memory");
    bytes
}

/// How much of a place a dot of that radius covers.
fn dot(distance: f32, radius: f32) -> f32 {
    (radius - distance + 0.5).clamp(0.0, 1.0)
}

/// Beads that turn, or leaves that do not.
fn around(asset: &str, turn: f32) -> RgbaImage {
    const SIDE: u32 = 144;
    const BEADS: [[u8; 3]; 3] = [[255, 196, 77], [255, 95, 162], [124, 200, 255]];
    const LEAVES: [[u8; 3]; 2] = [[92, 168, 50], [47, 125, 63]];
    let beads = asset.contains("beads");
    let (count, middle) = (if beads { 12 } else { 20 }, SIDE as f32 / 2.0);
    RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let (u, v) = (x as f32 - middle, y as f32 - middle);
        for i in 0..count {
            let angle = (i as f32 / count as f32 + turn / 4.0) * std::f32::consts::TAU;
            let (radius, [r, g, b]) =
                if beads { (8.0, BEADS[i % 3]) } else { (5.0 + (i % 3) as f32 * 2.0, LEAVES[i % 2]) };
            let far = middle * 0.88;
            let cover = dot((u - angle.cos() * far).hypot(v - angle.sin() * far), radius);
            if cover > 0.0 {
                return Rgba([r, g, b, (cover * 255.0) as u8]);
            }
        }
        Rgba([0; 4])
    })
}

/// Waves that fade towards the name.
fn plate(asset: &str) -> RgbaImage {
    let base = if asset.starts_with("sky") { [88.0, 170.0, 235.0] } else { [240.0, 130.0, 190.0] };
    RgbaImage::from_fn(448, 84, |x, y| {
        let (u, v) = (x as f32 / 448.0, y as f32 / 84.0);
        let light = 0.9 + (u * 14.0 + (v * 5.0).sin()).sin() * 0.2;
        let [r, g, b] = base.map(|c: f32| (c * light).min(255.0) as u8);
        Rgba([r, g, b, (u * 230.0) as u8])
    })
}

/// A drop of one colour or another.
fn badge_of(seed: usize) -> RgbaImage {
    let [r, g, b] = [[120, 160, 250], [90, 200, 160], [245, 110, 50]][seed % 3];
    RgbaImage::from_fn(48, 48, |x, y| {
        let (u, v) = (x as f32 - 24.0, y as f32 - 28.0);
        let narrow = if v < 0.0 { 1.0 - v / 26.0 } else { 1.0 };
        Rgba([r, g, b, (dot((u * narrow).hypot(v), 18.0) * 255.0) as u8])
    })
}
