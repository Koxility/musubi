//! Einstiegspunkt: Kommandozeile, Logging und Start der Oberfläche.

use std::io::{BufRead, Write};
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use musubi_core::domain::MediaKind;
use musubi_core::{
    AniListLoginFlow, Core, CoreOptions, Instance, Paths, PlayerBackend, PlayerCommand,
    SyncDirection,
};
use secrecy::SecretString;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "musubi",
    version,
    about = "Jellyfin streaming and AniList management"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Clone, Copy, ValueEnum)]
enum ServiceArg {
    Jellyfin,
    Anilist,
}

#[derive(Subcommand)]
enum Command {
    /// Start the app (also without a command)
    Gui {
        /// Start in the tray, without a window
        #[arg(long)]
        hidden: bool,
    },
    /// Bei einem Dienst anmelden
    Login {
        service: ServiceArg,
        /// AniList: Token von Hand einfügen statt lokalem Redirect
        #[arg(long)]
        pin: bool,
        /// Jellyfin: API-Key statt Passwort verwenden
        #[arg(long)]
        api_key: bool,
    },
    /// Von einem Dienst abmelden
    Logout { service: ServiceArg },
    /// Jellyfin und AniList abgleichen
    Sync {
        /// Nur anzeigen, nichts ändern
        #[arg(long)]
        dry_run: bool,
    },
}

fn init_logging(paths: &Paths) -> tracing_appender::non_blocking::WorkerGuard {
    let appender = tracing_appender::rolling::daily(&paths.state_dir, "musubi.log");
    let (writer, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_env("MUSUBI_LOG")
        .unwrap_or_else(|_| EnvFilter::new("warn,musubi=info,musubi_core=info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .init();
    guard
}

fn prompt(label: &str) -> Result<String> {
    print!("{label}: ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn prompt_secret(label: &str) -> Result<SecretString> {
    Ok(SecretString::from(rpassword::prompt_password(format!(
        "{label}: "
    ))?))
}

async fn login_jellyfin(core: &Core, api_key: bool) -> Result<()> {
    let default = core.config().jellyfin.url.unwrap_or_default();
    let mut url = prompt(&format!("Server URL [{default}]"))?;
    if url.is_empty() {
        url = default;
    }
    let user = prompt("Username")?;
    let name = if api_key {
        core.login_jellyfin_api_key(&url, prompt_secret("API key")?, &user)
            .await?
    } else {
        core.login_jellyfin(&url, &user, &prompt_secret("Password")?)
            .await?
    };
    println!("Logged in to Jellyfin as {name}.");
    Ok(())
}

async fn login_anilist(core: &Core, pin: bool) -> Result<()> {
    let use_pin = pin || core.config().anilist.login_flow == AniListLoginFlow::Pin;
    let viewer = if use_pin {
        println!(
            "Open this page and authorize Musubi:\n{}",
            core.anilist_authorize_url()
        );
        println!(
            "Afterwards copy the token, or the whole address of the page the browser lands \
             on, even if that page does not load."
        );
        let input = prompt_secret("Token or redirect URL")?;
        core.login_anilist_pin(secrecy::ExposeSecret::expose_secret(&input))
            .await?
    } else {
        println!("Waiting for the browser…");
        core.login_anilist_loopback().await?
    };
    println!("Logged in to AniList as {}.", viewer.name);
    Ok(())
}

async fn run_sync(core: &Core, dry_run: bool) -> Result<()> {
    core.refresh_list(MediaKind::Anime).await?;
    let rows = core.sync_diff().await?;
    if rows.is_empty() {
        println!("Jellyfin and AniList agree.");
        return Ok(());
    }
    for row in &rows {
        let direction = match row.direction {
            SyncDirection::Push => "-> AniList",
            SyncDirection::Pull => "-> Jellyfin",
            SyncDirection::Skip => "skip",
        };
        println!(
            "{:<45} Jellyfin {:>4}  AniList {:>4}  {direction}",
            row.media_title, row.jellyfin_progress, row.anilist_progress
        );
    }
    if dry_run {
        println!("Dry run, nothing changed.");
        return Ok(());
    }
    let report = core.apply_sync(&rows).await?;
    // Das Binary endet gleich: Auf die Outbox warten, damit Änderungen wirklich gesendet sind.
    for _ in 0..600 {
        if core.pending_writes().await?.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    println!(
        "{} pushed, {} episodes marked, {} conflicts, {} failed, {} writes still queued",
        report.pushed,
        report.pulled,
        report.conflicts,
        report.failed,
        core.pending_writes().await?.len()
    );
    Ok(())
}

fn core_options(player: Option<Arc<dyn PlayerBackend>>) -> CoreOptions {
    let mut options = CoreOptions {
        player,
        ..CoreOptions::default()
    };
    // Debug builds only: release builds send the token to AniList alone and ask GitHub
    // alone about updates.
    #[cfg(debug_assertions)]
    {
        options.anilist_endpoint = std::env::var("MUSUBI_DEV_ANILIST_ENDPOINT").ok();
        options.update_endpoint = std::env::var("MUSUBI_DEV_UPDATE_ENDPOINT").ok();
    }
    #[cfg(not(debug_assertions))]
    let _ = &mut options;
    options
}

fn run_gui(
    runtime: &tokio::runtime::Runtime,
    core: &Core,
    video: Option<musubi_gui::VideoLink>,
    instance: &Instance,
    hidden: bool,
) -> Result<()> {
    let _enter = runtime.enter();
    instance.serve(core);
    core.watch_airings();
    core.watch_arrivals();
    core.join_desktop();
    musubi_gui::run(core.clone(), video, hidden)?;
    runtime.block_on(async {
        let _ = core.player_command(PlayerCommand::Stop).await;
    });
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let paths = Paths::resolve().context("could not prepare the data directories")?;
    let _log_guard = init_logging(&paths);

    let runtime = tokio::runtime::Runtime::new()?;
    let hidden = match cli.command {
        None => Some(false),
        Some(Command::Gui { hidden }) => Some(hidden),
        _ => None,
    };
    // Before the database opens: two apps at once would both work through its queues.
    let instance = match hidden {
        Some(hidden) => match runtime.block_on(Instance::claim(!hidden)) {
            Some(instance) => Some(instance),
            None => return Ok(()),
        },
        None => None,
    };
    let (player, video) = match instance
        .is_some()
        .then(musubi_gui::embedded_player)
        .flatten()
    {
        Some((player, video)) => (Some(player), Some(video)),
        None => (None, None),
    };
    let core = runtime.block_on(Core::open(paths, core_options(player)))?;

    match cli.command {
        None | Some(Command::Gui { .. }) => {
            if let (Some(instance), Some(hidden)) = (&instance, hidden) {
                run_gui(&runtime, &core, video, instance, hidden)?;
            }
        }
        Some(Command::Login {
            service,
            pin,
            api_key,
        }) => runtime.block_on(async {
            match service {
                ServiceArg::Jellyfin => login_jellyfin(&core, api_key).await,
                ServiceArg::Anilist => login_anilist(&core, pin).await,
            }
        })?,
        Some(Command::Logout { service }) => runtime.block_on(async {
            match service {
                ServiceArg::Jellyfin => core.logout_jellyfin().await,
                ServiceArg::Anilist => core.logout_anilist().await,
            }
        })?,
        Some(Command::Sync { dry_run }) => runtime.block_on(run_sync(&core, dry_run))?,
    }
    let replacement = core.replacement();
    if let Some(instance) = instance {
        runtime.block_on(instance.release());
    }
    drop(core);
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    if let Some(mut next) = replacement {
        use std::os::unix::process::CommandExt;
        // Only comes back when it failed.
        return Err(next.exec()).context("could not start the new version");
    }
    Ok(())
}
