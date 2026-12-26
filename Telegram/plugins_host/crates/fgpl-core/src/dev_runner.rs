use crate::broker::{Account, Chat, DataProvider, OutgoingMessage, SendResult};
use crate::host_client::HostConfig;
use crate::manager::{InstallOptions, ManagerConfig, ManagerServices, PluginManager};
use crate::manifest::HostEnvironment;
use crate::package::{read_directory_package, write_archive};
use crate::permissions::GrantDecision;
use crate::semver::Version;
use crate::signature::json_to_cbor;
use fgpl_sys::process::HOST_FILE_NAME;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct RunOptions {
    pub target: PathBuf,
    pub host_directory: PathBuf,
    pub host: PathBuf,
    pub runtime: PathBuf,
    pub script: PathBuf,
    pub state: PathBuf,
    pub folder: PathBuf,
    pub app: String,
    pub account: String,
    pub grant: BTreeSet<String>,
    pub deny: BTreeSet<String>,
    pub no_sandbox: bool,
}

struct MockData;

impl DataProvider for MockData {
    fn chats(&self, _limit: usize) -> Vec<Chat> {
        vec![Chat {
            id: 1,
            title: "Dev Chat".to_string(),
            kind: "group".to_string(),
            unread: 0,
            pinned: false,
            secret: false,
            archived: false,
        }]
    }

    fn chat(&self, id: i64) -> Option<Chat> {
        Some(Chat {
            id,
            title: format!("Chat #{id}"),
            kind: "group".to_string(),
            unread: 0,
            pinned: false,
            secret: false,
            archived: false,
        })
    }

    fn account(&self) -> Account {
        Account {
            id: 1000,
            name: "Dev User".to_string(),
            username: "dev".to_string(),
            premium: true,
            phone: String::new(),
        }
    }

    fn send_message(&self, msg: &OutgoingMessage) -> SendResult {
        println!("[send chat={}] {}", msg.chat, msg.text);
        SendResult {
            error: String::new(),
            local_id: -1,
            server_id: 1,
        }
    }

    fn toast(&self, text: &str) {
        println!("[toast] {text}");
    }
}

pub fn run(options: &RunOptions) -> Result<i32, String> {
    let archive = if options.target.is_dir() {
        let dir_pkg = read_directory_package(&options.target)?;
        write_archive(&dir_pkg.document, dir_pkg.files)?
    } else {
        fs::read(&options.target)
            .map_err(|e| format!("cannot read {}: {e}", options.target.display()))?
    };

    let host_path = if !options.host.as_os_str().is_empty() {
        options.host.clone()
    } else if !options.runtime.as_os_str().is_empty() {
        options.runtime.join(HOST_FILE_NAME)
    } else {
        options.host_directory.join(HOST_FILE_NAME)
    };

    let state_root = if options.state.as_os_str().is_empty() {
        std::env::temp_dir().join(format!("fgpl_dev_{}", std::process::id()))
    } else {
        options.state.clone()
    };

    let mut env = HostEnvironment::default();
    if let Some(ver) = Version::parse(&options.app) {
        env.app = ver;
    }

    let mut host_cfg = HostConfig {
        path: host_path.to_string_lossy().into_owned(),
        unsandboxed_test_host: options.no_sandbox,
        ..HostConfig::default()
    };
    if options.no_sandbox {
        host_cfg.address_space_mb = 0;
    }

    let services = ManagerServices {
        data: Some(Arc::new(MockData)),
        log_sink: Some(Arc::new(|plugin, line| {
            println!("[{plugin}] {}", line.text);
        })),
        ..ManagerServices::default()
    };

    let mut manager = PluginManager::new(ManagerConfig {
        root: state_root,
        host: host_cfg,
        environment: env,
        services,
        ..ManagerConfig::default()
    });

    let report = manager
        .install(
            &archive,
            InstallOptions {
                allow_downgrade: true,
                accept_unsigned: true,
                accept_new_publisher: true,
                allow_reserved: true,
            },
        )
        .map_err(|e| e.details.join("; "))?;

    let mut granted = options.grant.clone();
    if granted.is_empty()
        && let Some(m) = manager.snapshot().manifests.get(&report.id)
    {
        for req in &m.permissions {
            if !options.deny.contains(&req.id) {
                granted.insert(req.id.clone());
            }
        }
    }

    let account = if options.account.is_empty() {
        "dev"
    } else {
        options.account.as_str()
    };
    manager.grant(
        &report.id,
        account,
        &GrantDecision {
            granted,
            chats: None,
            folder: options.folder.to_string_lossy().into_owned(),
        },
    );
    manager.set_enabled(&report.id, true);

    if !options.script.as_os_str().is_empty() {
        run_script(&mut manager, &report.id, account, &options.script)?;
    }

    manager.shutdown();
    Ok(0)
}

fn run_script(
    manager: &mut PluginManager,
    plugin_id: &str,
    account: &str,
    script: &Path,
) -> Result<(), String> {
    let raw = fs::read_to_string(script).map_err(|e| format!("cannot read script: {e}"))?;
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let val: serde_json::Value =
            serde_json::from_str(trimmed).map_err(|e| format!("script line {}: {e}", idx + 1))?;
        let cbor = json_to_cbor(&val);
        if !manager.send(plugin_id, account, &cbor) {
            return Err(format!("plugin failed on script line {}", idx + 1));
        }
    }
    Ok(())
}
