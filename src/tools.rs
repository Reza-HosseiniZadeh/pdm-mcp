//! The tool catalogue. Names, descriptions and schemas are fixed text; nothing
//! a website or an agent supplies is ever added to them.

use serde_json::{json, Value};

pub struct Tool {
    pub name: &'static str,
    pub description: &'static str,
    schema: fn() -> Value,
    read_only: bool,
    destructive: bool,
    open_world: bool,
}

impl Tool {
    pub fn definition(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": (self.schema)(),
            "annotations": {
                "readOnlyHint": self.read_only,
                "destructiveHint": self.destructive,
                "openWorldHint": self.open_world,
            },
        })
    }
}

pub fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.name == name)
}

pub fn definitions() -> Vec<Value> {
    TOOLS.iter().map(Tool::definition).collect()
}

const fn tool(
    name: &'static str,
    description: &'static str,
    schema: fn() -> Value,
    read_only: bool,
    destructive: bool,
    open_world: bool,
) -> Tool {
    Tool {
        name,
        description,
        schema,
        read_only,
        destructive,
        open_world,
    }
}

pub static TOOLS: [Tool; 15] = [
    tool(
        "add_download",
        "Download a file or video for the user with Persian Download Manager (PDM); use it when \
         the user asks for a download, even if they do not name PDM. By default the user is asked to \
         confirm each link in the PDM window and chooses the folder there; the tool waits up \
         to 50 seconds for the answer and reports confirmed, declined or \
         awaiting_confirmation; an awaiting link stays in PDM, so do not send it again. \
         Only one link can wait for confirmation at a time. If the user turned on \
         auto-confirm in PDM, the download is created at once in PDM's default folder and \
         PDM's queue starts it, except that a link ending in an executable or script file \
         name is still shown to the user for confirmation. The save folder cannot be \
         chosen from here. Use quality only for video pages.",
        schema_add_download,
        false,
        false,
        true,
    ),
    tool(
        "list_formats",
        "List the qualities PDM can download for a video page: duration and the \
         available heights, with the page's title under site_data. Limited to 10 calls a \
         minute.",
        schema_url_only,
        true,
        false,
        true,
    ),
    tool(
        "add_playlist",
        "Download the first videos of a playlist page. Playlists have no confirmation \
         window, so this works only when the user turned on auto-confirm in PDM Settings. \
         Each video counts toward the limit of 20 added downloads a minute; videos beyond \
         it are skipped and reported.",
        schema_add_playlist,
        false,
        false,
        true,
    ),
    tool(
        "list_downloads",
        "List downloads with state and progress, newest first. Links are shown without \
         their query string and no file paths are returned.",
        schema_list_downloads,
        true,
        false,
        false,
    ),
    tool(
        "get_download",
        "Get the state, progress, speed and remaining time of one download by id.",
        schema_id_only,
        true,
        false,
        false,
    ),
    tool(
        "wait_for_download",
        "Wait until a download completes, fails, is cancelled or paused, or until the \
         timeout passes (45 seconds unless timeout_seconds is given), and return its \
         state. Many clients cut a call at 60 seconds, so for a long download call this \
         again when timed_out is true.",
        schema_wait,
        true,
        false,
        false,
    ),
    tool(
        "pause_downloads",
        "Pause the given downloads, or all of them. Pausing all also stops the queue \
         from starting new downloads.",
        schema_ids_or_all,
        false,
        false,
        false,
    ),
    tool(
        "resume_downloads",
        "Resume the given paused downloads, or all of them. Resuming all also lets the \
         queue run again.",
        schema_ids_or_all,
        false,
        false,
        false,
    ),
    tool(
        "remove_downloads",
        "Remove finished (completed or cancelled) downloads from PDM's list. Downloaded \
         files are never deleted. Downloads that are not finished are not removed; they are \
         reported per id, and the user has to cancel them in PDM first.",
        schema_ids,
        false,
        true,
        false,
    ),
    tool(
        "get_statistics",
        "Summarize PDM: how many downloads are in each state, queue state and speed limit.",
        schema_none,
        true,
        false,
        false,
    ),
    tool(
        "list_queues",
        "Show the download queue: whether it is running or stopped and how many downloads \
         are active, waiting and paused.",
        schema_none,
        true,
        false,
        false,
    ),
    tool(
        "start_queue",
        "Start the download queue so waiting downloads begin.",
        schema_none,
        false,
        false,
        false,
    ),
    tool(
        "stop_queue",
        "Stop the download queue. Downloads the queue started are paused and wait for the \
         queue to start again.",
        schema_none,
        false,
        false,
        false,
    ),
    tool(
        "set_speed_limit",
        "Set PDM's overall download speed limit in megabytes per second. 0 removes the \
         limit.",
        schema_speed,
        false,
        false,
        false,
    ),
    tool(
        "show_pdm",
        "Open the PDM window.",
        schema_none,
        false,
        false,
        false,
    ),
];

fn object(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

fn url_property() -> Value {
    json!({
        "type": "string",
        "maxLength": 8192,
        "description": "http or https link, without a user name or password",
    })
}

fn quality_property() -> Value {
    json!({
        "anyOf": [
            {"type": "string", "enum": ["best", "audio"]},
            {"type": "integer", "minimum": 144, "maximum": 4320},
        ],
        "description": "Video pages only: \"best\", \"audio\" (MP3), or the highest height wanted, e.g. 720",
    })
}

fn id_property() -> Value {
    json!({"type": "integer", "minimum": 0, "description": "download id"})
}

fn ids_property() -> Value {
    json!({"type": "array", "items": id_property(), "minItems": 1, "maxItems": 100, "uniqueItems": true})
}

fn schema_none() -> Value {
    object(json!({}), &[])
}

fn schema_url_only() -> Value {
    object(json!({"url": url_property()}), &["url"])
}

fn schema_id_only() -> Value {
    object(json!({"id": id_property()}), &["id"])
}

fn schema_ids() -> Value {
    object(json!({"ids": ids_property()}), &["ids"])
}

fn schema_ids_or_all() -> Value {
    object(
        json!({
            "ids": ids_property(),
            "all": {"type": "boolean", "description": "act on every download instead of a list"},
        }),
        &[],
    )
}

fn schema_add_download() -> Value {
    object(
        json!({
            "url": url_property(),
            "filename": {"type": "string", "maxLength": 200, "description": "file name to save as; executables and scripts are refused"},
            "quality": quality_property(),
        }),
        &["url"],
    )
}

fn schema_add_playlist() -> Value {
    object(
        json!({
            "url": url_property(),
            "quality": quality_property(),
            "max_items": {"type": "integer", "minimum": 1, "maximum": 200, "description": "how many videos to add (default 50)"},
        }),
        &["url"],
    )
}

fn schema_list_downloads() -> Value {
    object(
        json!({
            "status": {"type": "string", "enum": ["queued", "downloading", "paused", "completed", "failed", "cancelled"]},
            "search": {"type": "string", "maxLength": 200, "description": "part of the file name"},
            "limit": {"type": "integer", "minimum": 1, "maximum": 200, "description": "default 50"},
        }),
        &[],
    )
}

fn schema_wait() -> Value {
    object(
        json!({
            "id": id_property(),
            "timeout_seconds": {"type": "integer", "minimum": 1, "maximum": 1800, "description": "default 45"},
        }),
        &["id"],
    )
}

fn schema_speed() -> Value {
    object(
        json!({"mbps": {"type": "number", "minimum": 0, "maximum": 10000}}),
        &["mbps"],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_the_documented_tools_exist() {
        let names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            [
                "add_download",
                "list_formats",
                "add_playlist",
                "list_downloads",
                "get_download",
                "wait_for_download",
                "pause_downloads",
                "resume_downloads",
                "remove_downloads",
                "get_statistics",
                "list_queues",
                "start_queue",
                "stop_queue",
                "set_speed_limit",
                "show_pdm",
            ]
        );
    }

    #[test]
    fn every_schema_is_a_closed_object() {
        for def in definitions() {
            let schema = &def["inputSchema"];
            assert_eq!(schema["type"], "object", "{}", def["name"]);
            assert_eq!(schema["additionalProperties"], false, "{}", def["name"]);
        }
    }

    #[test]
    fn no_tool_can_choose_a_folder_or_a_path() {
        for def in definitions() {
            let props = def["inputSchema"]["properties"].as_object().unwrap();
            for key in props.keys() {
                for forbidden in ["folder", "dir", "path", "save", "delete", "open", "reveal"] {
                    assert!(!key.contains(forbidden), "{} has {key}", def["name"]);
                }
            }
        }
    }

    #[test]
    fn descriptions_are_present_and_short() {
        for def in definitions() {
            let text = def["description"].as_str().unwrap();
            assert!(!text.is_empty() && text.len() < 800, "{}", def["name"]);
        }
    }

    #[test]
    fn add_download_says_when_to_use_it_and_keeps_its_rules() {
        let def = definitions()
            .into_iter()
            .find(|d| d["name"] == "add_download")
            .unwrap();
        let text = def["description"].as_str().unwrap();
        assert!(text.starts_with(
            "Download a file or video for the user with Persian Download Manager (PDM); \
             use it when the user asks for a download, even if they do not name PDM."
        ));
        for kept in ["confirm", "awaiting_confirmation", "executable"] {
            assert!(text.contains(kept), "{kept}");
        }
    }
}
