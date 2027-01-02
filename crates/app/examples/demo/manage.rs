//! What administers a guild on official Discord, for the pretend server of `bots`: AutoMod,
//! questions and rules for newcomers, integrations, a template, an address of its own. Everything
//! is kept in memory. "Bot lab" is ours; we have just joined "Newcomers".

use serde_json::{Map, Value, json};
use std::sync::{Mutex, PoisonError};
use turbocord_core::{Snowflake, clock};

/// Where we are not the owner, but someone who just came.
pub const CLUB: &str = "30";
const OURS: &str = "10";
const ME: &str = "1";
const GATE: &str = "MEMBER_VERIFICATION_GATE_ENABLED";

pub struct Manage(Mutex<Known>);

struct Known {
    /// Of our guild.
    features: Vec<&'static str>,
    rules: Vec<Value>,
    /// By guild.
    onboarding: Map<String, Value>,
    verification: Map<String, Value>,
    integrations: Vec<Value>,
    permissions: Vec<Value>,
    template: Option<Value>,
    vanity: (Value, u64),
    next: u64,
}

/// What a request becomes: an answer, and events for who is connected.
pub struct Outcome {
    pub status: u16,
    pub body: Value,
    pub events: Vec<(&'static str, Value)>,
}

fn done(body: Value) -> Option<Outcome> {
    Some(Outcome { status: 200, body, events: Vec::new() })
}

fn empty() -> Option<Outcome> {
    Some(Outcome { status: 204, body: Value::Null, events: Vec::new() })
}

fn refused(status: u16, code: u32, message: &str) -> Option<Outcome> {
    Some(Outcome { status, body: json!({ "code": code, "message": message }), events: Vec::new() })
}

fn option(id: u32, title: &str, description: &str, emoji: &str, roles: Value, channels: Value) -> Value {
    json!({ "id": id.to_string(), "title": title, "description": description, "role_ids": roles, "channel_ids": channels,
        "emoji": { "id": null, "name": emoji, "animated": false } })
}

fn merge(into: &mut Value, from: &Value) {
    for (key, value) in from.as_object().into_iter().flatten() {
        into[key] = value.clone();
    }
}

/// The options of a question are written with three fields, and read with an emoji.
fn readable(mut prompts: Value) -> Value {
    let options = prompts.as_array_mut().into_iter().flatten().filter_map(|p| p["options"].as_array_mut()).flatten();
    for option in options {
        option["emoji"] =
            json!({ "id": option["emoji_id"], "name": option["emoji_name"], "animated": option["emoji_animated"] });
    }
    prompts
}

/// The second guild, as `READY` gives it, and our place in it.
pub fn club() -> (Value, Value) {
    let role = |id: &str, name: &str, color: u32, position: u32, permissions: &str| json!({ "id": id, "name": name, "color": color, "position": position, "permissions": permissions });
    let channel = |id: u32, kind: u8, name: &str, parent: Option<&str>| json!({ "id": id.to_string(), "type": kind, "name": name, "position": id, "parent_id": parent });
    let now = clock::to_iso(clock::now_ms());
    // See, write, read the history, react, join, speak.
    let usual = ((1u64 << 10) | (1 << 11) | (1 << 16) | (1 << 6) | (1 << 20) | (1 << 21)).to_string();
    let guild = json!({
        "id": CLUB, "name": "Newcomers", "owner_id": "2", "joined_at": now, "member_count": 1280,
        "features": ["COMMUNITY", "GUILD_ONBOARDING", "MEMBER_VERIFICATION_GATE_ENABLED"],
        "roles": [role(CLUB, "@everyone", 0, 0, &usual), role("31", "Players", 0x9B59B6, 1, "0"), role("32", "Painters", 0xE91E63, 2, "0")],
        "channels": [
            channel(33, 4, "Information", None), channel(34, 0, "welcome", Some("33")), channel(35, 5, "news", Some("33")),
            channel(36, 4, "Talk", None), channel(37, 0, "general", Some("36")), channel(38, 0, "paintings", Some("36")), channel(39, 2, "Lounge", Some("36")),
        ],
    });
    let me = json!({ "user_id": ME, "roles": [], "joined_at": now, "pending": true, "flags": 0 });
    (guild, me)
}

fn template(name: &str, description: Value) -> Value {
    json!({
        "code": "hgM48av5Q69A", "name": name, "description": description, "usage_count": 42, "is_dirty": true,
        "creator": { "id": ME, "username": "loic" }, "source_guild_id": OURS,
        "created_at": "2026-03-02T10:00:00+00:00", "updated_at": clock::to_iso(clock::now_ms() - 3 * 86_400_000),
        "serialized_source_guild": {
            "name": "Bot lab",
            "roles": [{ "id": 0, "name": "@everyone", "color": 0 }, { "id": 1, "name": "Cooks", "color": 0xE67E22 }, { "id": 2, "name": "Guests", "color": 0x3498DB }],
            "channels": [
                { "id": 1, "type": 4, "name": "Kitchen", "position": 0, "parent_id": null },
                { "id": 2, "type": 0, "name": "recipes", "position": 0, "parent_id": 1 },
                { "id": 3, "type": 15, "name": "questions", "position": 1, "parent_id": 1 },
                { "id": 4, "type": 4, "name": "Around the table", "position": 1, "parent_id": null },
                { "id": 5, "type": 0, "name": "general", "position": 0, "parent_id": 4 },
                { "id": 6, "type": 2, "name": "Dinner", "position": 0, "parent_id": 4 },
            ],
        },
    })
}

impl Manage {
    pub fn new() -> Self {
        let rule = |id: &str, name: &str, trigger: u8, event: u8, metadata: Value, actions: Value, enabled: bool| {
            json!({ "id": id, "guild_id": OURS, "name": name, "creator_id": ME, "event_type": event, "trigger_type": trigger,
                "trigger_metadata": metadata, "actions": actions, "enabled": enabled, "exempt_roles": ["20"], "exempt_channels": ["13"] })
        };
        let rules = vec![
            rule(
                "500",
                "Spoilers of recipes",
                1,
                1,
                json!({ "keyword_filter": ["secret sauce", "*pineapple*", "ketchup*"], "regex_patterns": ["(?i)p+i+z+a+"], "allow_list": ["pineapple juice"] }),
                json!([{ "type": 1, "metadata": { "custom_message": "We do not talk about that here." } }, { "type": 2, "metadata": { "channel_id": "13" } }, { "type": 3, "metadata": { "duration_seconds": 600 } }]),
                true,
            ),
            rule("501", "Spam", 3, 1, json!({}), json!([{ "type": 1, "metadata": {} }]), true),
            rule(
                "502",
                "Too many mentions",
                5,
                1,
                json!({ "mention_total_limit": 8, "mention_raid_protection_enabled": true }),
                json!([{ "type": 1, "metadata": {} }, { "type": 2, "metadata": { "channel_id": "13" } }]),
                false,
            ),
        ];
        let prompt =
            |id: u32, kind: u8, title: &str, single: bool, required: bool, arrival: bool, options: Vec<Value>| {
                json!({ "id": id.to_string(), "type": kind, "title": title, "single_select": single,
            "required": required, "in_onboarding": arrival, "options": options })
            };
        let ours = json!({
            "guild_id": OURS, "enabled": false, "mode": 0, "below_requirements": true, "default_channel_ids": ["11", "13"],
            "prompts": [
                prompt(600, 0, "What do you cook?", false, true, true, vec![
                    option(601, "Pizza", "With or without pineapple", "🍕", json!(["20"]), json!([])),
                    option(602, "Cakes", "", "🍰", json!([]), json!(["12"])),
                ]),
                prompt(610, 1, "Where are you from?", true, false, false, vec![option(611, "Somewhere", "", "🌍", json!(["21"]), json!([]))]),
            ],
        });
        let countries = ["France", "Belgique", "Canada", "Suisse", "Maroc", "Sénégal", "Japan", "Brazil"];
        let countries =
            (720..).zip(countries).map(|(id, c)| option(id, c, "", "📍", json!(["31"]), json!([]))).collect();
        let club = json!({
            "guild_id": CLUB, "enabled": true, "mode": 1, "below_requirements": false, "default_channel_ids": ["34", "35", "37"],
            "responses": [], "onboarding_prompts_seen": {}, "onboarding_responses_seen": {},
            "prompts": [
                prompt(700, 0, "What brings you here?", false, true, true, vec![
                    option(701, "Playing together", "Evenings, mostly", "🎮", json!(["31"]), json!([])),
                    option(702, "Painting", "Oil, watercolour, pixels…", "🎨", json!(["32"]), json!(["38"])),
                    option(703, "Just talking", "", "💬", json!([]), json!(["37"])),
                ]),
                prompt(710, 0, "Do you want to hear about events?", true, false, true, vec![
                    option(711, "Yes", "A message a week", "🔔", json!(["31"]), json!(["35"])),
                    option(712, "No", "", "🔕", json!(["32"]), json!([])),
                ]),
                prompt(719, 1, "Where are you from?", true, false, false, countries),
            ],
        });
        let terms = |rules: Value| json!({ "field_type": "TERMS", "label": "Read and agree to the server rules", "description": null, "automations": null, "required": true, "values": rules });
        let ask = |kind: &str, label: &str, more: Value| {
            let mut field = json!({ "field_type": kind, "label": label, "description": null, "automations": null, "required": true });
            merge(&mut field, &more);
            field
        };
        let verification = [
            (
                OURS,
                json!({ "version": "2026-12-21T16:08:17.822000+00:00", "description": "A place for those who cook with bots.", "form_fields": [
                    terms(json!(["Be kind: no insult, no harassment.", "No advertising without asking a moderator first."])),
                    ask("TEXT_INPUT", "What is your favourite dish?", json!({ "placeholder": null })),
                ] }),
            ),
            (
                CLUB,
                json!({ "version": "2026-12-21T16:08:17.822000+00:00", "description": "Games, paintings, and people to share them with.", "form_fields": [
                    terms(json!([
                        "Be kind: no insult, no harassment, no hate speech.",
                        "No spam or self-promotion without the agreement of a moderator. This includes private messages to other members.",
                        "No age-restricted content, whether texts, images or links.",
                        "If something is against the rules or makes you feel unsafe, tell a moderator.",
                    ])),
                ] }),
            ),
        ];
        let application = |id: &str, name: &str, description: &str, bot: bool| {
            json!({ "id": id, "name": name, "description": description, "icon": null,
            "bot": bot.then(|| json!({ "id": id, "username": name, "bot": true })) })
        };
        let integrations = vec![
            json!({ "id": "800", "name": "Helper", "type": "discord", "enabled": true, "account": { "id": "50", "name": "Helper" },
                "application": application("50", "Helper", "Buttons, menus and forms, for every occasion.", true),
                "scopes": ["bot", "applications.commands"], "user": { "id": ME, "username": "loic" } }),
            json!({ "id": "801", "name": "Weather", "type": "discord", "enabled": true, "account": { "id": "60", "name": "Weather" },
                "application": application("60", "Weather", "", false), "scopes": ["applications.commands"], "user": { "id": "2", "username": "ana" } }),
            json!({ "id": "802", "name": "cooking_with_ana", "type": "twitch", "enabled": true, "account": { "id": "9", "name": "cooking_with_ana" },
                "role_id": "21", "subscriber_count": 1240, "synced_at": clock::to_iso(clock::now_ms() - 7_200_000), "user": { "id": "2", "username": "ana" } }),
        ];
        let permissions = vec![
            json!({ "id": "50", "application_id": "50", "guild_id": OURS, "permissions": [{ "id": "20", "type": 1, "permission": true }, { "id": OURS, "type": 1, "permission": false }] }),
            json!({ "id": "100", "application_id": "50", "guild_id": OURS, "permissions": [{ "id": "11", "type": 3, "permission": false }, { "id": "2", "type": 2, "permission": true }] }),
        ];
        Self(Mutex::new(Known {
            features: vec!["COMMUNITY", "VANITY_URL", "MEMBER_VERIFICATION_MANUAL_APPROVAL"],
            rules,
            onboarding: [(OURS.to_owned(), ours), (CLUB.to_owned(), club)].into_iter().collect(),
            verification: verification.map(|(id, v)| (id.to_owned(), v)).into_iter().collect(),
            integrations,
            permissions,
            template: None,
            vanity: (json!("bot-lab"), 318),
            next: 5000,
        }))
    }

    pub fn features(&self) -> Vec<&'static str> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).features.clone()
    }

    /// Answers what concerns this file.
    pub fn answer(&self, method: &str, path: &[&str], body: &Value) -> Option<Outcome> {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = &mut *known;
        known.next += 1;
        let new = known.next.to_string();
        let position = |list: &[Value], id: &str| list.iter().position(|r| r["id"] == *id);
        let ours = path.get(1) == Some(&OURS);
        match (method, path) {
            (_, ["guilds", CLUB, "auto-moderation" | "integrations" | "templates" | "vanity-url", ..]) => {
                refused(403, 50013, "Missing Permissions")
            }
            // ---- AutoMod ----
            ("GET", ["guilds", OURS, "auto-moderation", "rules"]) => done(known.rules.clone().into()),
            ("POST", ["guilds", OURS, "auto-moderation", "rules"]) => {
                let mut rule = json!({ "id": new, "guild_id": OURS, "creator_id": ME });
                merge(&mut rule, body);
                known.rules.push(rule.clone());
                done(rule)
            }
            (_, ["guilds", OURS, "auto-moderation", "rules", id]) => {
                let Some(at) = position(&known.rules, id) else { return refused(404, 0, "404: Not Found") };
                if method == "DELETE" {
                    known.rules.remove(at);
                    return empty();
                }
                merge(&mut known.rules[at], body);
                done(known.rules[at].clone())
            }
            // ---- Newcomers ----
            ("GET", ["guilds", guild, "onboarding"]) => done(known.onboarding.get(*guild)?.clone()),
            ("PUT", ["guilds", OURS, "onboarding"]) => {
                let onboarding = &mut known.onboarding[OURS];
                let mut body = body.clone();
                if let Some(prompts) = body.get("prompts").cloned() {
                    body["prompts"] = readable(prompts);
                }
                merge(onboarding, &body);
                let enough = onboarding["default_channel_ids"].as_array().is_some_and(|c| c.len() > 2);
                onboarding["below_requirements"] = (!enough).into();
                done(onboarding.clone())
            }
            ("POST" | "PUT", ["guilds", CLUB, "onboarding-responses"]) => {
                let onboarding = &mut known.onboarding[CLUB];
                onboarding["responses"] = body["onboarding_responses"].clone();
                for seen in ["onboarding_prompts_seen", "onboarding_responses_seen"] {
                    onboarding[seen] = body[seen].clone();
                }
                let given = onboarding["prompts"].as_array()?.iter().filter_map(|p| p["options"].as_array()).flatten();
                let given = given.filter(|o| onboarding["responses"].as_array().is_some_and(|r| r.contains(&o["id"])));
                let mut roles: Vec<Value> = given.filter_map(|o| o["role_ids"].as_array()).flatten().cloned().collect();
                roles.dedup();
                let member =
                    json!({ "guild_id": CLUB, "roles": roles, "flags": 10, "user": { "id": ME, "username": "loic" } });
                Some(Outcome { status: 204, body: Value::Null, events: vec![("GUILD_MEMBER_UPDATE", member)] })
            }
            ("GET", ["guilds", guild, "member-verification"]) => done(known.verification.get(*guild)?.clone()),
            ("PATCH", ["guilds", OURS, "member-verification"]) => {
                let verification = &mut known.verification[OURS];
                merge(verification, body);
                verification["version"] = clock::to_iso(clock::now_ms()).into();
                let answer = verification.clone();
                let Some(on) = body["enabled"].as_bool() else { return done(answer) };
                known.features.retain(|f| *f != GATE);
                known.features.extend(on.then_some(GATE));
                let guild = json!({ "id": OURS, "name": "Bot lab", "owner_id": ME, "premium_tier": 3, "features": known.features });
                Some(Outcome { status: 200, body: answer, events: vec![("GUILD_UPDATE", guild)] })
            }
            ("PUT", ["guilds", CLUB, "requests", "@me"]) => {
                let agreed = body["form_fields"].as_array().is_some_and(|f| f.iter().all(|f| f["response"] == true));
                if !agreed {
                    return refused(400, 50035, "Invalid Form Body");
                }
                let request = json!({ "guild_id": CLUB, "user_id": ME, "application_status": "APPROVED" });
                let member = json!({ "guild_id": CLUB, "roles": ["31"], "pending": false, "flags": 10, "user": { "id": ME, "username": "loic" } });
                Some(Outcome { status: 201, body: request, events: vec![("GUILD_MEMBER_UPDATE", member)] })
            }
            // ---- Integrations ----
            ("GET", ["guilds", OURS, "integrations"]) => done(known.integrations.clone().into()),
            ("DELETE", ["guilds", OURS, "integrations", id]) => {
                known.integrations.retain(|i| i["id"] != **id);
                empty()
            }
            ("GET", ["guilds", OURS, "webhooks"]) => done(json!([
                { "id": "900", "type": 2, "name": "Rust news", "channel_id": "11", "guild_id": OURS,
                    "source_guild": { "id": "77", "name": "Rust" }, "source_channel": { "id": "78", "name": "announcements" } },
                { "id": "901", "type": 1, "name": "Captain Hook", "channel_id": "12", "guild_id": OURS },
            ])),
            ("GET", ["applications", application, "guilds", OURS, "commands", "permissions"]) => {
                let own = known.permissions.iter().filter(|p| p["application_id"] == **application);
                done(own.cloned().collect())
            }
            ("PUT", ["applications", application, "guilds", OURS, "commands", command, "permissions"]) => {
                let new = json!({ "id": command, "application_id": application, "guild_id": OURS, "permissions": body["permissions"] });
                known.permissions.retain(|p| p["id"] != **command);
                known.permissions.push(new.clone());
                done(new)
            }
            // ---- Template ----
            ("GET", ["guilds", OURS, "templates"]) => done(known.template.iter().cloned().collect()),
            ("POST", ["guilds", OURS, "templates"]) => {
                let made = template(body["name"].as_str().unwrap_or_default(), body["description"].clone());
                known.template = Some(made.clone());
                done(made)
            }
            (_, ["guilds", OURS, "templates", _]) => {
                let Some(template) = &mut known.template else { return refused(404, 10057, "Unknown guild template") };
                match method {
                    "PATCH" => merge(template, body),
                    "PUT" => {
                        template["is_dirty"] = Value::Null;
                        template["updated_at"] = clock::to_iso(clock::now_ms()).into();
                    }
                    _ => {
                        known.template = None;
                        return empty();
                    }
                }
                done(template.clone())
            }
            ("GET", ["guilds", "templates", "hgM48av5Q69A"]) => {
                let usual = || template("A kitchen for friends", json!("Recipes, questions and a table to sit at."));
                done(known.template.clone().unwrap_or_else(usual))
            }
            ("POST", ["guilds", "templates", "hgM48av5Q69A"]) => {
                let id = Snowflake::from_timestamp_ms(clock::now_ms());
                let source = template("", Value::Null)["serialized_source_guild"].clone();
                let real = |n: &Value| n.as_u64().map(|n| (id.0 + n).to_string());
                let channels = source["channels"].as_array()?.iter().map(|c| {
                    json!({ "id": real(&c["id"]), "type": c["type"], "name": c["name"], "position": c["position"], "parent_id": real(&c["parent_id"]) })
                });
                let guild = json!({ "id": id, "name": body["name"], "owner_id": ME, "joined_at": clock::to_iso(clock::now_ms()), "member_count": 1,
                    "roles": [{ "id": id, "name": "@everyone", "permissions": "0" }], "channels": channels.collect::<Value>(),
                    "members": [{ "user": { "id": ME, "username": "loic" }, "roles": [] }] });
                Some(Outcome { status: 201, body: guild.clone(), events: vec![("GUILD_CREATE", guild)] })
            }
            ("GET", ["guilds", "templates", _]) => refused(404, 10057, "Unknown guild template"),
            // ---- The rest ----
            ("GET", ["guilds", OURS, "vanity-url"]) => done(json!({ "code": known.vanity.0, "uses": known.vanity.1 })),
            ("PATCH", ["guilds", OURS, "vanity-url"]) => {
                if body["code"] == "taken" {
                    return refused(400, 50020, "Invite code is either invalid or taken.");
                }
                known.vanity = (body["code"].clone(), 0);
                done(json!({ "code": known.vanity.0, "uses": 0 }))
            }
            ("GET", ["guilds", OURS, "invites"]) => done(json!([])),
            ("GET", ["guilds", OURS]) => done(json!({ "id": OURS, "name": "Bot lab", "approximate_member_count": 1284,
                "approximate_presence_count": 213, "max_members": 500_000, "premium_tier": 3, "premium_subscription_count": 17 })),
            ("GET", ["guilds", _, "auto-moderation" | "integrations" | "templates" | "vanity-url", ..]) if !ours => {
                refused(404, 0, "404: Not Found")
            }
            _ => None,
        }
    }
}
