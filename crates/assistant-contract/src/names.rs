use serde::{Deserialize, Serialize};

/// Known host permissions for contract 0.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "timers.read")]
    TimersRead,
    #[serde(rename = "timers.write")]
    TimersWrite,
    #[serde(rename = "alarms.read")]
    AlarmsRead,
    #[serde(rename = "alarms.write")]
    AlarmsWrite,
    #[serde(rename = "notes.read")]
    NotesRead,
    #[serde(rename = "notes.write")]
    NotesWrite,
    #[serde(rename = "system.read")]
    SystemRead,
}

impl Permission {
    pub const ALL: [Permission; 7] = [
        Permission::TimersRead,
        Permission::TimersWrite,
        Permission::AlarmsRead,
        Permission::AlarmsWrite,
        Permission::NotesRead,
        Permission::NotesWrite,
        Permission::SystemRead,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Permission::TimersRead => "timers.read",
            Permission::TimersWrite => "timers.write",
            Permission::AlarmsRead => "alarms.read",
            Permission::AlarmsWrite => "alarms.write",
            Permission::NotesRead => "notes.read",
            Permission::NotesWrite => "notes.write",
            Permission::SystemRead => "system.read",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "timers.read" => Some(Permission::TimersRead),
            "timers.write" => Some(Permission::TimersWrite),
            "alarms.read" => Some(Permission::AlarmsRead),
            "alarms.write" => Some(Permission::AlarmsWrite),
            "notes.read" => Some(Permission::NotesRead),
            "notes.write" => Some(Permission::NotesWrite),
            "system.read" => Some(Permission::SystemRead),
            _ => None,
        }
    }

    pub const fn is_write(self) -> bool {
        matches!(
            self,
            Permission::TimersWrite | Permission::AlarmsWrite | Permission::NotesWrite
        )
    }
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<Permission> for String {
    fn from(value: Permission) -> Self {
        value.as_str().to_string()
    }
}

/// Standard tool-name verbs for contract 0.1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verb {
    Help,
    List,
    Get,
    Search,
    Create,
    Update,
    Append,
    Delete,
    Cancel,
    Send,
}

impl Verb {
    pub const ALL: [Verb; 10] = [
        Verb::Help,
        Verb::List,
        Verb::Get,
        Verb::Search,
        Verb::Create,
        Verb::Update,
        Verb::Append,
        Verb::Delete,
        Verb::Cancel,
        Verb::Send,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Verb::Help => "help",
            Verb::List => "list",
            Verb::Get => "get",
            Verb::Search => "search",
            Verb::Create => "create",
            Verb::Update => "update",
            Verb::Append => "append",
            Verb::Delete => "delete",
            Verb::Cancel => "cancel",
            Verb::Send => "send",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "help" => Some(Verb::Help),
            "list" => Some(Verb::List),
            "get" => Some(Verb::Get),
            "search" => Some(Verb::Search),
            "create" => Some(Verb::Create),
            "update" => Some(Verb::Update),
            "append" => Some(Verb::Append),
            "delete" => Some(Verb::Delete),
            "cancel" => Some(Verb::Cancel),
            "send" => Some(Verb::Send),
            _ => None,
        }
    }
}

/// Host capability names exposed to WASM plugins and used by built-in plugins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Capability {
    #[serde(rename = "timers.create")]
    TimersCreate,
    #[serde(rename = "timers.list")]
    TimersList,
    #[serde(rename = "timers.get")]
    TimersGet,
    #[serde(rename = "timers.cancel")]
    TimersCancel,
    #[serde(rename = "notes.list")]
    NotesList,
    #[serde(rename = "notes.search")]
    NotesSearch,
    #[serde(rename = "notes.get")]
    NotesGet,
    #[serde(rename = "notes.create")]
    NotesCreate,
    #[serde(rename = "notes.append")]
    NotesAppend,
}

impl Capability {
    pub const ALL: [Capability; 9] = [
        Capability::TimersCreate,
        Capability::TimersList,
        Capability::TimersGet,
        Capability::TimersCancel,
        Capability::NotesList,
        Capability::NotesSearch,
        Capability::NotesGet,
        Capability::NotesCreate,
        Capability::NotesAppend,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Capability::TimersCreate => "timers.create",
            Capability::TimersList => "timers.list",
            Capability::TimersGet => "timers.get",
            Capability::TimersCancel => "timers.cancel",
            Capability::NotesList => "notes.list",
            Capability::NotesSearch => "notes.search",
            Capability::NotesGet => "notes.get",
            Capability::NotesCreate => "notes.create",
            Capability::NotesAppend => "notes.append",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "timers.create" => Some(Capability::TimersCreate),
            "timers.list" => Some(Capability::TimersList),
            "timers.get" => Some(Capability::TimersGet),
            "timers.cancel" => Some(Capability::TimersCancel),
            "notes.list" => Some(Capability::NotesList),
            "notes.search" => Some(Capability::NotesSearch),
            "notes.get" => Some(Capability::NotesGet),
            "notes.create" => Some(Capability::NotesCreate),
            "notes.append" => Some(Capability::NotesAppend),
            _ => None,
        }
    }

    pub const fn required_permission(self) -> Permission {
        match self {
            Capability::TimersCreate | Capability::TimersCancel => Permission::TimersWrite,
            Capability::TimersList | Capability::TimersGet => Permission::TimersRead,
            Capability::NotesCreate | Capability::NotesAppend => Permission::NotesWrite,
            Capability::NotesList | Capability::NotesSearch | Capability::NotesGet => {
                Permission::NotesRead
            }
        }
    }

    pub const fn is_write(self) -> bool {
        self.required_permission().is_write()
    }
}

impl std::fmt::Display for Capability {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_names_round_trip() {
        for permission in Permission::ALL {
            assert_eq!(Permission::parse(permission.as_str()), Some(permission));
            let json = serde_json::to_value(permission).expect("serialize permission");
            assert_eq!(json, serde_json::Value::String(permission.to_string()));
            let parsed: Permission = serde_json::from_value(json).expect("deserialize permission");
            assert_eq!(parsed, permission);
        }
    }

    #[test]
    fn verb_names_round_trip() {
        for verb in Verb::ALL {
            assert_eq!(Verb::parse(verb.as_str()), Some(verb));
            let json = serde_json::to_value(verb).expect("serialize verb");
            assert_eq!(json, serde_json::Value::String(verb.as_str().to_string()));
            let parsed: Verb = serde_json::from_value(json).expect("deserialize verb");
            assert_eq!(parsed, verb);
        }
    }

    #[test]
    fn capability_names_round_trip_and_map_to_permissions() {
        for capability in Capability::ALL {
            assert_eq!(Capability::parse(capability.as_str()), Some(capability));
            let json = serde_json::to_value(capability).expect("serialize capability");
            assert_eq!(
                json,
                serde_json::Value::String(capability.as_str().to_string())
            );
            let parsed: Capability = serde_json::from_value(json).expect("deserialize capability");
            assert_eq!(parsed, capability);
            assert_eq!(
                capability.is_write(),
                capability.required_permission().is_write()
            );
        }
    }
}
