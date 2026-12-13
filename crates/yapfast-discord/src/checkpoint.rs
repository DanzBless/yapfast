//! Discord's annual Checkpoint recap (`GET /checkpoint`, `POST /checkpoint/loot`).

use serde_json::Value;

use crate::ready;

/// Parsed Checkpoint recap for the signed-in Discord account.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Checkpoint {
    /// Raw availability string from Discord (e.g. `"full"`, `"partial"`, `"none"`).
    pub availability: String,
    /// True once Discord reports a generated/claimed Checkpoint character.
    pub has_character: bool,
    /// Character / card title if Discord returned one.
    pub character_name: Option<String>,
    pub power_level: f64,
    pub power_percentile: Option<f64>,
    pub voice_minutes: f64,
    pub voice_percentile: Option<f64>,
    pub messages_sent: u64,
    pub messages_percentile: Option<f64>,
    pub emojis_sent: u64,
    pub emojis_percentile: Option<f64>,
    pub total_days_played: u64,
    pub total_days_played_percentile: Option<f64>,
    pub total_games_played: u64,
    pub total_games_played_percentile: Option<f64>,
    pub top_games: Vec<CheckpointGame>,
    pub top_guilds: Vec<CheckpointGuild>,
    pub top_emojis: Vec<CheckpointEmoji>,
    pub sidekick: Option<CheckpointSidekick>,
    pub top_users: Vec<CheckpointFriend>,
}

/// A top game entry in the Checkpoint recap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckpointGame {
    pub id: String,
    pub name: String,
    pub sessions: u64,
    pub icon: Option<String>,
    pub cover: Option<String>,
}

/// A top server entry in the Checkpoint recap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckpointGuild {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub days_interacted: Option<u64>,
    pub days_percentile: Option<f64>,
    pub messages_sent: Option<u64>,
    pub voice_minutes: Option<f64>,
}

/// A top emoji entry in the Checkpoint recap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckpointEmoji {
    pub name: String,
    pub id: Option<String>,
    pub animated: bool,
    pub picture: Option<String>,
}

/// A friend / sidekick user referenced in the Checkpoint recap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckpointFriend {
    pub id: String,
    pub name: String,
    pub username: String,
    pub avatar: String,
    pub tag: Option<String>,
}

/// The account's top Checkpoint sidekick and shared activity totals.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CheckpointSidekick {
    pub user: CheckpointFriend,
    pub messages_sent: u64,
    pub voice_minutes: f64,
}

impl Checkpoint {
    /// Parses Discord's `GET /checkpoint` JSON payload.
    pub fn parse(value: &Value) -> Self {
        let availability = value["availability"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let character = &value["character"];
        let has_character = !character.is_null();
        let character_name = character["name"]
            .as_str()
            .or_else(|| character["title"].as_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned);

        let stats = value
            .get("stats")
            .filter(|section| section.is_object())
            .unwrap_or(value);

        let power = &stats["power"];
        let power_level = power["power_level"]
            .as_f64()
            .or_else(|| stats["power_level"].as_f64())
            .unwrap_or(0.0);
        let power_percentile = power["power_level_percentile"].as_f64();

        let voice = &stats["voice"];
        let voice_minutes = voice["total_voice_minutes"]
            .as_f64()
            .or_else(|| voice["total_duration"].as_f64().map(|secs| secs / 60.0))
            .unwrap_or(0.0);
        let voice_percentile = voice["total_voice_minutes_percentile"].as_f64();

        let messages = &stats["messages"];
        let messages_sent = messages["num_messages_sent"]
            .as_u64()
            .or_else(|| messages["num_messages"].as_u64())
            .unwrap_or(0);
        let messages_percentile = messages["num_messages_sent_percentile"].as_f64();

        let emojis = &stats["emojis"];
        let emojis_sent = emojis["num_emojis_sent"].as_u64().unwrap_or(0);
        let emojis_percentile = emojis["num_emojis_sent_percentile"].as_f64();
        let top_emojis = emojis["emojis"]
            .as_array()
            .map(|list| list.iter().filter_map(parse_emoji).collect())
            .unwrap_or_default();

        let games = &stats["games"];
        let total_days_played = games["total_days_played"].as_u64().unwrap_or(0);
        let total_days_played_percentile = games["total_days_played_percentile"].as_f64();
        let total_games_played = games["total_games_played"].as_u64().unwrap_or(0);
        let total_games_played_percentile = games["total_games_played_percentile"].as_f64();
        let top_games = games["games"]
            .as_array()
            .map(|list| list.iter().filter_map(parse_game).collect())
            .unwrap_or_default();

        let guilds = &stats["guilds"];
        let top_guilds = guilds["guilds"]
            .as_array()
            .map(|list| list.iter().filter_map(parse_guild).collect())
            .unwrap_or_default();

        let sidekick = stats.get("sidekick").and_then(parse_sidekick);

        let top_users = stats["users"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|entry| {
                        let user = entry.get("user").unwrap_or(entry);
                        parse_friend(user)
                    })
                    .collect()
            })
            .unwrap_or_default();

        Self {
            availability,
            has_character,
            character_name,
            power_level,
            power_percentile,
            voice_minutes,
            voice_percentile,
            messages_sent,
            messages_percentile,
            emojis_sent,
            emojis_percentile,
            total_days_played,
            total_days_played_percentile,
            total_games_played,
            total_games_played_percentile,
            top_games,
            top_guilds,
            top_emojis,
            sidekick,
            top_users,
        }
    }

    /// Whether Discord returned personal stats to display.
    pub fn has_stats(&self) -> bool {
        self.power_level > 0.0
            || self.voice_minutes > 0.0
            || self.messages_sent > 0
            || !self.top_games.is_empty()
            || !self.top_guilds.is_empty()
            || self.sidekick.is_some()
    }
}

fn non_empty_str(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

fn parse_emoji(entry: &Value) -> Option<CheckpointEmoji> {
    let raw = entry
        .get("emoji")
        .filter(|e| e.is_object())
        .unwrap_or(entry);
    let name = non_empty_str(&raw["name"])?.to_owned();
    let id = non_empty_str(&raw["id"]).map(str::to_owned);
    let animated = raw["animated"].as_bool().unwrap_or(false);
    let picture = id
        .as_deref()
        .map(|emoji_id| format!("{}/emojis/{emoji_id}.png?size=64", ready::cdn()));
    Some(CheckpointEmoji {
        name,
        id,
        animated,
        picture,
    })
}

fn parse_game(entry: &Value) -> Option<CheckpointGame> {
    let game = entry.get("game").filter(|g| g.is_object()).unwrap_or(entry);
    let name = non_empty_str(&game["name"])?.to_owned();
    let id = non_empty_str(&game["id"]).unwrap_or_default().to_owned();
    let sessions = entry["num_sessions"].as_u64().unwrap_or(0);
    let icon = non_empty_str(&game["icon_hash"])
        .or_else(|| non_empty_str(&game["icon"]))
        .filter(|_| !id.is_empty())
        .map(|hash| ready::application_icon(&id, hash));
    let cover = non_empty_str(&game["cover_image_hash"])
        .filter(|_| !id.is_empty())
        .map(|hash| format!("{}/app-assets/{id}/store/{hash}.png?size=256", ready::cdn()));
    Some(CheckpointGame {
        id,
        name,
        sessions,
        icon,
        cover,
    })
}

fn parse_guild(entry: &Value) -> Option<CheckpointGuild> {
    let guild = entry
        .get("guild")
        .filter(|g| g.is_object())
        .unwrap_or(entry);
    let name = non_empty_str(&guild["name"])?.to_owned();
    let id = non_empty_str(&guild["id"]).unwrap_or_default().to_owned();
    let icon = non_empty_str(&guild["icon"])
        .filter(|_| !id.is_empty())
        .map(|hash| ready::server_icon(&id, hash));
    Some(CheckpointGuild {
        id,
        name,
        icon,
        days_interacted: entry["num_days_interacted"].as_u64(),
        days_percentile: entry["num_days_interacted_percentile"].as_f64(),
        messages_sent: entry["num_messages_sent"].as_u64(),
        voice_minutes: entry["num_voice_minutes"].as_f64(),
    })
}

fn parse_friend(user: &Value) -> Option<CheckpointFriend> {
    let id = non_empty_str(&user["id"])?.to_owned();
    let username = non_empty_str(&user["username"])
        .unwrap_or_default()
        .to_owned();
    let name = non_empty_str(&user["global_name"])
        .map(str::to_owned)
        .unwrap_or_else(|| username.clone());
    if name.is_empty() {
        return None;
    }
    let avatar = ready::avatar(&id, non_empty_str(&user["avatar"]));
    let tag = non_empty_str(&user["primary_guild"]["tag"])
        .or_else(|| non_empty_str(&user["clan"]["tag"]))
        .map(str::to_owned);
    Some(CheckpointFriend {
        id,
        name,
        username,
        avatar,
        tag,
    })
}

fn parse_sidekick(entry: &Value) -> Option<CheckpointSidekick> {
    if !entry.is_object() {
        return None;
    }
    let user = parse_friend(entry.get("user")?)?;
    Some(CheckpointSidekick {
        user,
        messages_sent: entry["num_messages_sent"].as_u64().unwrap_or(0),
        voice_minutes: entry["num_voice_minutes"].as_f64().unwrap_or(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_live_nested_checkpoint_schema() {
        let payload = json!({
            "availability": "full",
            "character": null,
            "stats": {
                "power": {
                    "power_level": 12345.67,
                    "power_level_percentile": 92.5
                },
                "voice": {
                    "total_voice_minutes": 6000.0,
                    "total_voice_minutes_percentile": 88.4
                },
                "messages": {
                    "num_messages_sent": 420,
                    "num_messages_sent_percentile": 75.0
                },
                "emojis": {
                    "num_emojis_sent": 35,
                    "num_emojis_sent_percentile": 61.2,
                    "emojis": [
                        { "name": "👍" },
                        { "id": "100000000000000001", "name": "party_cat", "animated": true }
                    ]
                },
                "games": {
                    "total_days_played": 48,
                    "total_days_played_percentile": 64.0,
                    "total_games_played": 5,
                    "total_games_played_percentile": 55.5,
                    "games": [
                        {
                            "num_sessions": 84,
                            "game": {
                                "id": "700136079562375258",
                                "name": "VALORANT",
                                "icon_hash": "0123456789abcdef0123456789abcdef",
                                "cover_image_hash": "fedcba9876543210fedcba9876543210"
                            }
                        }
                    ]
                },
                "guilds": {
                    "guilds": [
                        {
                            "num_days_interacted": 72,
                            "num_days_interacted_percentile": 85.0,
                            "num_messages_sent": 250,
                            "num_voice_minutes": 3200.0,
                            "guild": {
                                "id": "200000000000000002",
                                "name": "Example Guild",
                                "icon": "11111111111111111111111111111111"
                            }
                        }
                    ]
                },
                "sidekick": {
                    "num_messages_sent": 14,
                    "num_voice_minutes": 1800.0,
                    "user": {
                        "id": "300000000000000003",
                        "username": "sidekick_user",
                        "global_name": "Alex",
                        "avatar": "22222222222222222222222222222222",
                        "primary_guild": { "tag": "SQUAD" }
                    }
                },
                "users": [
                    {
                        "user": {
                            "id": "400000000000000004",
                            "username": "pal_one",
                            "global_name": "Sam",
                            "avatar": null
                        }
                    }
                ]
            }
        });

        let parsed = Checkpoint::parse(&payload);
        assert_eq!(parsed.availability, "full");
        assert!(!parsed.has_character);
        assert!(parsed.has_stats());
        assert!((parsed.power_level - 12345.67).abs() < 0.01);
        assert_eq!(parsed.power_percentile, Some(92.5));
        assert!((parsed.voice_minutes - 6000.0).abs() < 0.01);
        assert_eq!(parsed.messages_sent, 420);
        assert_eq!(parsed.emojis_sent, 35);
        assert_eq!(parsed.total_days_played, 48);
        assert_eq!(parsed.total_games_played, 5);

        assert_eq!(parsed.top_emojis.len(), 2);
        assert_eq!(parsed.top_emojis[0].name, "👍");
        assert!(parsed.top_emojis[0].picture.is_none());
        assert_eq!(parsed.top_emojis[1].name, "party_cat");
        assert!(parsed.top_emojis[1].animated);
        assert!(
            parsed.top_emojis[1]
                .picture
                .as_deref()
                .is_some_and(|url| url.contains("/emojis/100000000000000001.png"))
        );

        assert_eq!(parsed.top_games.len(), 1);
        assert_eq!(parsed.top_games[0].name, "VALORANT");
        assert_eq!(parsed.top_games[0].sessions, 84);
        assert!(
            parsed.top_games[0]
                .icon
                .as_deref()
                .is_some_and(|url| url.contains("/app-icons/700136079562375258/"))
        );

        assert_eq!(parsed.top_guilds.len(), 1);
        assert_eq!(parsed.top_guilds[0].name, "Example Guild");
        assert_eq!(parsed.top_guilds[0].days_interacted, Some(72));
        assert!(
            parsed.top_guilds[0]
                .icon
                .as_deref()
                .is_some_and(|url| url.contains("/icons/200000000000000002/"))
        );

        let sidekick = parsed.sidekick.as_ref().expect("sidekick parsed");
        assert_eq!(sidekick.user.name, "Alex");
        assert_eq!(sidekick.user.tag.as_deref(), Some("SQUAD"));
        assert!(
            sidekick
                .user
                .avatar
                .contains("/avatars/300000000000000003/")
        );
        assert_eq!(sidekick.messages_sent, 14);

        assert_eq!(parsed.top_users.len(), 1);
        assert_eq!(parsed.top_users[0].name, "Sam");
        assert!(parsed.top_users[0].avatar.contains("/embed/avatars/"));
    }

    #[test]
    fn parses_unavailable_and_claimed_character_payloads() {
        let none = Checkpoint::parse(&json!({ "availability": "none" }));
        assert_eq!(none.availability, "none");
        assert!(!none.has_stats());
        assert!(!none.has_character);

        let claimed = Checkpoint::parse(&json!({
            "availability": "full",
            "character": { "name": "Starbound" }
        }));
        assert!(claimed.has_character);
        assert_eq!(claimed.character_name.as_deref(), Some("Starbound"));
    }
}
