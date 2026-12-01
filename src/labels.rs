//! Display names for the ids the API uses (keep in sync with `server/db/schema.ts` in modlist-org).

pub const GAMES: [&str; 3] = ["adofai", "rhythm-doctor", "dancing-line"];
pub const CATEGORIES: [&str; 5] = ["ui", "gameplay", "utility", "visuals", "library"];
pub const LOADERS: [&str; 3] = ["melonloader", "umm", "bepinex"];
pub const PLATFORMS: [&str; 3] = ["windows", "macos", "linux"];

pub fn game(id: &str) -> &str {
    match id {
        "adofai" => "A Dance of Fire and Ice",
        "rhythm-doctor" => "Rhythm Doctor",
        "dancing-line" => "Dancing Line",
        _ => id,
    }
}

pub fn category(id: &str) -> &str {
    match id {
        "ui" => "UI/UX",
        "gameplay" => "Gameplay",
        "utility" => "Utility",
        "visuals" => "Visuals",
        "library" => "Library / API",
        _ => id,
    }
}

pub fn loader(id: &str) -> &str {
    match id {
        "melonloader" => "MelonLoader",
        "umm" => "Unity Mod Manager",
        "bepinex" => "BepInEx",
        _ => id,
    }
}

pub fn platform(id: &str) -> &str {
    match id {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        _ => id,
    }
}
