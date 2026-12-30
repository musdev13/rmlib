use std::path::Path;

/// Whether Discord runs, without connecting to it. `channel` is as for
/// [`Presence::at`](super::Presence::at).
pub fn discord_is_open(channel: Option<&Path>) -> bool {
    open(channel)
}

#[cfg(windows)]
fn open(channel: Option<&Path>) -> bool {
    // The list can miss a pipe while others are closed
    is_listed(channel) || is_listed(channel)
}

#[cfg(windows)]
fn is_listed(channel: Option<&Path>) -> bool {
    // Asking about one pipe would already connect to it
    let Ok(pipes) = std::fs::read_dir(r"\\.\pipe\") else {
        return false;
    };
    let wanted = channel.map(|path| path.to_string_lossy().to_lowercase());
    pipes.flatten().any(|pipe| {
        let name = pipe.file_name().to_string_lossy().to_lowercase();
        match &wanted {
            Some(path) => path.rsplit('\\').next() == Some(&name),
            None => name
                .strip_prefix("discord-ipc-")
                .is_some_and(|number| number.len() == 1 && number.as_bytes()[0].is_ascii_digit()),
        }
    })
}

#[cfg(unix)]
fn open(channel: Option<&Path>) -> bool {
    if let Some(path) = channel {
        return path.exists();
    }
    // The places the crate looks in
    let within = [
        "",
        "app/com.discordapp.Discord",
        "app/com.discordapp.DiscordCanary",
        "app/dev.vencord.Vesktop",
        ".flatpak/com.discordapp.Discord/xdg-run",
        ".flatpak/com.discordapp.DiscordCanary/xdg-run",
        ".flatpak/dev.vencord.Vesktop/xdg-run",
        "snap.discord-canary",
        "snap.discord",
    ];
    ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"]
        .iter()
        .filter_map(std::env::var_os)
        .any(|base| {
            within.iter().any(|dir| {
                let dir = Path::new(&base).join(dir);
                (0..10).any(|number| dir.join(format!("discord-ipc-{number}")).exists())
            })
        })
}
