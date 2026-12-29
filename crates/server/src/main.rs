use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use std::{
    io::Read,
    path::{Path, PathBuf},
    thread::available_parallelism,
};
use tracing_subscriber::EnvFilter;
use turbocord_server::{Server, admin::Admin, check::Verdict, config::Config};

/// Self-hosted chat server for TurboCord.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// Configuration file. Every setting can also come from TURBOCORD_* variables.
    #[arg(long, short, env = "TURBOCORD_CONFIG", global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start the server.
    Run,
    /// Write the configuration, create the first account, its guild and an invitation.
    Init(Init),
    /// Manage accounts.
    #[command(subcommand)]
    User(User),
    /// Manage invitations to register.
    #[command(subcommand)]
    Invite(Invite),
    /// Copy all data into a directory, even while the server runs.
    Backup { directory: PathBuf },
    /// Say whether voice can work with this configuration, as far as this machine can tell.
    Check,
}

#[derive(Args)]
struct Init {
    /// Name of the first account, which administers the server.
    #[arg(long)]
    owner: String,
    /// DNS name of this server; turns automatic HTTPS on.
    #[arg(long)]
    domain: Option<String>,
    /// Told to the certificate authority, for problems with the certificate.
    #[arg(long)]
    email: Option<String>,
    /// Where to keep messages, accounts and files.
    #[arg(long)]
    data_dir: Option<PathBuf>,
    /// Name of the first guild.
    #[arg(long, default_value = "TurboCord")]
    guild: String,
    #[command(flatten)]
    password: Password,
}

#[derive(Subcommand)]
enum User {
    /// Create an account.
    Add {
        username: String,
        /// May invite people to the server itself.
        #[arg(long)]
        admin: bool,
        #[command(flatten)]
        password: Password,
    },
    /// Give an account a new password and sign it out everywhere.
    ResetPassword {
        username: String,
        #[command(flatten)]
        password: Password,
    },
    /// Keep someone out: signs an account out and refuses its logins. Its messages stay.
    Disable { username: String },
    /// Let a disabled account in again.
    Enable { username: String },
    /// Turn two-factor authentication off, for someone who lost their codes.
    #[command(name = "reset-2fa")]
    ResetTwoFactor { username: String },
}

/// A password never goes on the command line, which other users can see.
#[derive(Args)]
struct Password {
    /// Read the password from the standard input instead of generating one.
    #[arg(long)]
    password_stdin: bool,
}

#[derive(Subcommand)]
enum Invite {
    /// Create an invitation to register.
    Create {
        /// How many accounts it can create; 0 for no limit.
        #[arg(long, default_value_t = 1)]
        uses: u32,
        /// Days before it expires; 0 for never.
        #[arg(long, default_value_t = 7)]
        days: u64,
        /// Identifier of a guild that new accounts join.
        #[arg(long)]
        guild: Option<u64>,
    },
}

impl Password {
    /// The password, and whether it has to be shown.
    fn read(&self) -> Result<(String, bool)> {
        if !self.password_stdin {
            return Ok((turbocord_server::generate_password(), true));
        }
        let mut password = String::new();
        std::io::stdin().take(1024).read_to_string(&mut password)?;
        Ok((password.trim_end_matches(['\r', '\n']).to_owned(), false))
    }
}

/// Gives memory back to the system instead of keeping it for later. By default
/// glibc holds on to the 19 MiB blocks used to hash passwords, several times over.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
#[allow(unsafe_code)]
fn return_memory() {
    // SAFETY: only sets allocator parameters, before any other thread exists.
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20);
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}
#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn return_memory() {}

fn main() -> Result<()> {
    return_memory();
    let cli = Cli::parse();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).with_target(false).with_writer(std::io::stderr).init();

    let path = cli.config.clone().unwrap_or_else(|| "turbocord-server.toml".into());
    if let Command::Init(init) = &cli.command {
        return initialize(&path, init);
    }
    let config = Config::load(&path, cli.config.is_some())?;
    match cli.command {
        Command::Run => run(config),
        Command::Init(_) => unreachable!("handled above"),
        Command::User(User::Add { username, admin, password }) => {
            let (password, show) = password.read()?;
            let username = username.to_lowercase();
            Admin::open(config)?.add_user(&username, &password, admin)?;
            println!("Account {username} created.");
            show_password(&password, show);
            Ok(())
        }
        Command::User(User::ResetPassword { username, password }) => {
            let (password, show) = password.read()?;
            Admin::open(config)?.reset_password(&username, &password)?;
            println!("New password set for {username}; all its devices are signed out.");
            show_password(&password, show);
            Ok(())
        }
        Command::User(User::Disable { username }) => {
            Admin::open(config)?.set_disabled(&username, true)?;
            println!("Account {username} disabled; its devices are signed out within a minute.");
            Ok(())
        }
        Command::User(User::Enable { username }) => {
            Admin::open(config)?.set_disabled(&username, false)?;
            println!("Account {username} enabled.");
            Ok(())
        }
        Command::User(User::ResetTwoFactor { username }) => {
            Admin::open(config)?.reset_second_factor(&username)?;
            println!("Two-factor authentication is off for {username}.");
            Ok(())
        }
        Command::Invite(Invite::Create { uses, days, guild }) => {
            let admin = Admin::open(config)?;
            show_invite(
                &admin,
                &admin.invite(uses, days.saturating_mul(86_400), guild.map(turbocord_model::Snowflake))?,
            );
            Ok(())
        }
        Command::Backup { directory } => {
            Admin::open(config)?.backup(&directory)?;
            println!("Backup written to {}.", directory.display());
            Ok(())
        }
        Command::Check => {
            let findings = turbocord_server::check::voice(&config);
            findings.iter().for_each(|finding| println!("{finding}"));
            let wrong = findings.iter().filter(|f| f.verdict == Verdict::Wrong).count();
            if wrong > 0 {
                bail!("{wrong} to correct before voice works");
            }
            Ok(())
        }
    }
}

fn show_password(password: &str, show: bool) {
    if show {
        println!("Password: {password}\nIt is not shown again. It can be changed in the application.");
    }
}

fn show_invite(admin: &Admin, code: &str) {
    println!("Server:     {}\nInvitation: {code}", admin.public_url());
}

fn initialize(path: &Path, init: &Init) -> Result<()> {
    if !path.exists() {
        let mut text = include_str!("../../../deploy/turbocord-server.example.toml").to_owned();
        // Quoted as TOML does, whatever was typed.
        let mut set = |line: &str, key: &str, value: Option<&str>| {
            if let Some(value) = value {
                let value = toml::Value::String(value.to_owned());
                text = text.replacen(line, &format!("{key} = {value}"), 1);
            }
        };
        set("# domain = \"chat.example.org\"", "domain", init.domain.as_deref());
        set("# email = \"you@example.org\"", "email", init.email.as_deref());
        set("data_dir = \"data\"", "data_dir", init.data_dir.as_deref().and_then(Path::to_str));
        std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))?;
        println!("Configuration written to {}.", path.display());
    } else if init.domain.is_some() || init.email.is_some() || init.data_dir.is_some() {
        println!("{} already exists: edit it to change the domain, address or directory.", path.display());
    }
    let admin = Admin::open(Config::load(path, true)?)?;
    if admin.has_users()? {
        bail!("this server already has accounts; use `user add` or `invite create`");
    }
    let (password, show) = init.password.read()?;
    let owner = admin.add_user(&init.owner, &password, true)?;
    let guild = admin.create_guild(owner, &init.guild)?;
    println!("Account {} created, with the guild {}.", init.owner.to_lowercase(), init.guild);
    show_password(&password, show);
    println!("\nAn invitation for up to 10 people, valid for 7 days:");
    show_invite(&admin, &admin.invite(10, 7 * 86_400, Some(guild))?);
    Ok(())
}

fn run(config: Config) -> Result<()> {
    // Few threads: each costs memory, and the database is the limit anyway.
    let threads = available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .max_blocking_threads(8)
        .enable_all()
        .build()?;
    let served = runtime.block_on(async {
        let server = Server::bind(config)?;
        tracing::info!("listening on {}, reached at {}", server.address(), server.urls().http);
        server.run(stop_signal()).await
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    served
}

/// Ctrl+C, or a service manager asking to stop.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
