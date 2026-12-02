use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use biliguard_contract::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use zeroize::{Zeroize, Zeroizing};

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub(crate) fn error(kind: ErrorKind, text: impl Into<String>) -> ServiceError {
    ServiceError::new(kind, text)
}

pub(crate) trait Context<T> {
    fn storage(self) -> Result<T>;
    fn io(self) -> Result<T>;
}
impl<T, E: std::fmt::Display> Context<T> for std::result::Result<T, E> {
    fn storage(self) -> Result<T> {
        self.map_err(|e| error(ErrorKind::Storage, e.to_string()))
    }
    fn io(self) -> Result<T> {
        self.map_err(|e| error(ErrorKind::Io, e.to_string()))
    }
}

pub(crate) fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::getrandom(&mut bytes).map_err(|_| error(ErrorKind::Internal, "系统随机数不可用"))?;
    Ok(bytes)
}

fn create_private(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path)
}

fn lock_file(dir: &Path) -> Result<File> {
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("instance.lock"))
        .io()?;
    #[cfg(windows)]
    let locked = {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            Storage::FileSystem::{LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx},
            System::IO::OVERLAPPED,
        };
        // The handle and offset remain valid for this synchronous call.
        unsafe {
            LockFileEx(
                f.as_raw_handle(),
                LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut std::mem::zeroed::<OVERLAPPED>(),
            ) != 0
        }
    };
    #[cfg(unix)]
    let locked = {
        use std::os::fd::AsRawFd;
        unsafe extern "C" {
            fn flock(fd: std::ffi::c_int, operation: std::ffi::c_int) -> std::ffi::c_int;
        }
        // LOCK_EX | LOCK_NB. The file keeps the lock until the last handle closes.
        unsafe { flock(f.as_raw_fd(), 2 | 4) == 0 }
    };
    if !locked {
        return Err(error(
            ErrorKind::DataDirectoryInUse,
            "数据目录正在使用或无法独占",
        ));
    }
    Ok(f)
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct Credential {
    pub session: String,
    #[serde(rename = "CSRF")]
    pub csrf: String,
    #[serde(rename = "UID")]
    pub uid: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refresh_token: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pending_confirm: String,
}

impl Drop for Credential {
    fn drop(&mut self) {
        self.session.zeroize();
        self.csrf.zeroize();
        self.uid.zeroize();
        self.refresh_token.zeroize();
        self.pending_confirm.zeroize();
    }
}

pub(crate) struct Session {
    pub mid: Mid,
    pub name: String,
    pub face: String,
    pub credential: Credential,
}

pub(crate) struct Store {
    pub db: Connection,
    pub dir: PathBuf,
    key: Zeroizing<[u8; 32]>,
    _lock: File,
}

pub(crate) type SharedStore = Arc<Mutex<Option<Store>>>;

pub(crate) async fn db<T: Send + 'static>(
    store: &SharedStore,
    operation: impl FnOnce(&mut Store) -> Result<T> + Send + 'static,
) -> Result<T> {
    let store = Arc::clone(store);
    tokio::task::spawn_blocking(move || {
        let mut guard = store
            .lock()
            .map_err(|_| error(ErrorKind::Internal, "数据库锁已损坏"))?;
        let store = guard
            .as_mut()
            .ok_or_else(|| error(ErrorKind::ShuttingDown, "服务已关闭"))?;
        operation(store)
    })
    .await
    .map_err(|_| error(ErrorKind::Internal, "数据库工作线程退出"))?
}

const SCHEMA: &str = include_str!("../../../schema.sql");

impl Store {
    pub fn open(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir).io()?;
        let dir = dir.canonicalize().io()?;
        let lock = lock_file(&dir)?;
        let mut db = Connection::open(dir.join("biliguard.db")).storage()?;
        db.busy_timeout(std::time::Duration::from_secs(5))
            .storage()?;
        let version: i64 = db
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .storage()?;
        if !(0..=7).contains(&version) {
            return Err(error(
                ErrorKind::UnsupportedSchema,
                format!("不支持数据库版本 {version}"),
            ));
        }
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA foreign_keys=ON;",
        )
        .storage()?;
        let path = dir.join("session.key");
        let raw = Zeroizing::new(match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let key = Zeroizing::new(random::<32>()?);
                let mut file = create_private(&path).io()?;
                file.write_all(&*key).io()?;
                file.sync_all().io()?;
                key.to_vec()
            }
            Err(e) => return Err(error(ErrorKind::Io, e.to_string())),
        });
        let key = Zeroizing::new(
            <[u8; 32]>::try_from(raw.as_slice())
                .map_err(|_| error(ErrorKind::CorruptSession, "会话密钥长度无效"))?,
        );
        if (1..7).contains(&version) {
            let prefix = match version {
                1..=4 => "before-cleaner-v5-",
                5 => "before-blacklist-v6-",
                _ => "before-workbench-v7-",
            };
            snapshot(&db, &dir, prefix)?;
        }
        let tx = db.transaction().storage()?;
        tx.execute_batch(SCHEMA).storage()?;
        for (table, column, sql) in [
            (
                "scan_tasks",
                "origin",
                "ALTER TABLE scan_tasks ADD COLUMN origin TEXT NOT NULL DEFAULT 'manual'",
            ),
            (
                "scan_threads",
                "missing",
                "ALTER TABLE scan_threads ADD COLUMN missing INTEGER NOT NULL DEFAULT 0",
            ),
            (
                "blacklist_candidates",
                "active",
                "ALTER TABLE blacklist_candidates ADD COLUMN active INTEGER NOT NULL DEFAULT 1",
            ),
        ] {
            if !tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
                    params![table, column],
                    |r| r.get::<_, bool>(0),
                )
                .storage()?
            {
                tx.execute_batch(sql).storage()?;
            }
        }
        if version < 2 {
            tx.execute_batch("UPDATE scan_tasks SET status='queued',error='',updated=unixepoch() WHERE status='failed' AND error LIKE '二级评论已到末页，但唯一评论数 % 少于接口报告的 %';").storage()?;
            if version == 1 {
                audit(&tx, "升级扫描断点", "旧版二级评论差额任务已重新排队")?;
            }
        }
        if version < 5 {
            tx.execute("INSERT INTO detection_versions(config,created) VALUES(json_object('mode','cleaner','threshold',60,'commit',?1),?2)", params![crate::detector::REVISION,now()]).storage()?;
            tx.execute_batch("UPDATE blacklist_candidates SET active=0; UPDATE detection_runs SET status='superseded' WHERE status IN ('ready','running');").storage()?;
        }
        crate::detector::seed_callouts(&tx)?;
        tx.execute_batch("PRAGMA user_version=7;
            UPDATE follow_sync_runs SET status='failed',finished=unixepoch(),error='程序重启，同步中断' WHERE status='running';
            UPDATE scan_tasks SET status='queued' WHERE status='running';
            UPDATE account_actions SET status='unknown',detail='程序重启，须核验真实关系' WHERE status='pending';").storage()?;
        put(&tx, "automatic", 0)?;
        tx.commit().storage()?;
        Ok(Self {
            db,
            dir,
            key,
            _lock: lock,
        })
    }

    pub fn session(&self) -> Result<Option<Session>> {
        let raw = self
            .db
            .query_row(
                "SELECT owner,name,face,encrypted FROM account_sessions WHERE slot=1",
                [],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Vec<u8>>(3)?,
                    ))
                },
            )
            .optional()
            .storage()?;
        raw.map(|(mid, name, face, blob)| {
            Ok(Session {
                mid,
                name,
                face,
                credential: decode(&self.key, mid, &blob)?,
            })
        })
        .transpose()
    }

    pub fn save_session(&mut self, session: &Session, new_login: bool) -> Result<()> {
        let blob = encode(&self.key, session.mid, &session.credential, random()?)?;
        let tx = self.db.transaction().storage()?;
        tx.execute(
            "INSERT OR REPLACE INTO account_sessions VALUES(1,?1,?2,?3,?4)",
            params![session.mid, session.name, session.face, blob],
        )
        .storage()?;
        if new_login {
            put(&tx, "automatic", 0)?;
        }
        audit(
            &tx,
            if new_login {
                "登录"
            } else {
                "续期登录会话"
            },
            &session.mid.to_string(),
        )?;
        tx.commit().storage()
    }
}

fn encode(key: &[u8; 32], mid: Mid, c: &Credential, nonce: [u8; 12]) -> Result<Vec<u8>> {
    let plain = Zeroizing::new(serde_json::to_vec(c).storage()?);
    let cipher = Aes256Gcm::new(key.into());
    let encrypted = cipher
        .encrypt(
            Nonce::from_slice(&nonce),
            Payload {
                msg: &plain,
                aad: mid.to_string().as_bytes(),
            },
        )
        .map_err(|_| error(ErrorKind::CorruptSession, "无法加密会话"))?;
    Ok([nonce.as_slice(), &encrypted].concat())
}

fn decode(key: &[u8; 32], mid: Mid, blob: &[u8]) -> Result<Credential> {
    let fail = || error(ErrorKind::CorruptSession, "登录会话无法验证，请重新扫码");
    if blob.len() < 28 {
        return Err(fail());
    }
    let plain = Zeroizing::new(
        Aes256Gcm::new(key.into())
            .decrypt(
                Nonce::from_slice(&blob[..12]),
                Payload {
                    msg: &blob[12..],
                    aad: mid.to_string().as_bytes(),
                },
            )
            .map_err(|_| fail())?,
    );
    let c: Credential = serde_json::from_slice(&plain).map_err(|_| fail())?;
    if c.uid != mid.to_string() || c.session.is_empty() || c.csrf.is_empty() {
        return Err(fail());
    }
    Ok(c)
}

pub(crate) fn get(db: &Connection, key: &str) -> Result<Option<String>> {
    db.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
        r.get(0)
    })
    .optional()
    .storage()
}
pub(crate) fn number(db: &Connection, key: &str, default: i64) -> Result<i64> {
    Ok(get(db, key)?
        .and_then(|s| s.parse().ok())
        .unwrap_or(default))
}
pub(crate) fn put(db: &Connection, key: &str, value: impl ToString) -> Result<()> {
    db.execute(
        "INSERT INTO settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value.to_string()],
    )
    .storage()?;
    Ok(())
}
pub(crate) fn audit(db: &Connection, action: &str, detail: &str) -> Result<()> {
    db.execute(
        "INSERT INTO operation_logs(action,detail,time) VALUES(?1,?2,?3)",
        params![action, detail, now()],
    )
    .storage()?;
    Ok(())
}

fn snapshot(db: &Connection, dir: &Path, prefix: &str) -> Result<PathBuf> {
    let backups = dir.join("backups");
    fs::create_dir_all(&backups).io()?;
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let date: String = db
        .query_row(
            "SELECT strftime('%Y%m%d-%H%M%S',?1,'unixepoch','localtime')",
            [t.as_secs() as i64],
            |r| r.get(0),
        )
        .storage()?;
    let target = backups.join(format!("{prefix}{date}.{:09}.db", t.subsec_nanos()));
    let tmp = backups.join(format!(".{}.db", hex::encode(random::<12>()?)));
    let result = db
        .execute(
            "VACUUM INTO ?1",
            [tmp.to_str()
                .ok_or_else(|| error(ErrorKind::Io, "备份路径无效"))?],
        )
        .storage()
        .and_then(|_| fs::rename(&tmp, &target).io());
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(|_| target)
}

fn backup_kind(name: &str) -> Option<BackupKind> {
    use std::sync::LazyLock;
    static NAME: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:(automatic|manual|before-workbench-v7|before-blacklist-v6|before-cleaner-v5|before-detection-v4)-)?[0-9]{8}-[0-9]{6}\.[0-9]{9}\.db$").unwrap()
    });
    let captures = NAME.captures(name)?;
    Some(match captures.get(1).map(|v| v.as_str()) {
        Some("automatic") => BackupKind::Automatic,
        Some("manual") => BackupKind::Manual,
        Some(_) => BackupKind::BeforeUpgrade,
        None => BackupKind::Legacy,
    })
}
fn backup_info(path: &Path) -> Result<BackupInfo> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let kind = backup_kind(name).ok_or_else(|| error(ErrorKind::InvalidInput, "备份名无效"))?;
    let meta = fs::symlink_metadata(path).io()?;
    if !meta.is_file() {
        return Err(error(ErrorKind::InvalidInput, "备份必须是普通文件"));
    }
    let modified = meta
        .modified()
        .io()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    Ok(BackupInfo {
        name: name.into(),
        size_bytes: meta.len(),
        modified,
        kind,
    })
}
pub(crate) fn backups(store: &Store) -> Result<Vec<BackupInfo>> {
    let entries = match fs::read_dir(store.dir.join("backups")) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(error(ErrorKind::Io, e.to_string())),
    };
    let mut files: Vec<_> = entries
        .filter_map(|v| backup_info(&v.ok()?.path()).ok())
        .collect();
    files.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| b.name.cmp(&a.name))
    });
    Ok(files)
}
pub(crate) fn backup(store: &Store, automatic: bool) -> Result<BackupInfo> {
    let file = snapshot(
        &store.db,
        &store.dir,
        if automatic { "automatic-" } else { "manual-" },
    )?;
    let info = backup_info(&file)?;
    audit(&store.db, "数据库备份", &info.name)?;
    Ok(info)
}
pub(crate) fn export_backup(store: &Store, name: &str, dest: &Path) -> Result<()> {
    if backup_kind(name).is_none() {
        return Err(error(ErrorKind::InvalidInput, "备份名无效"));
    }
    let source = store.dir.join("backups").join(name);
    let info = backup_info(&source)?;
    let mut reader = File::open(source).io()?;
    atomic_file(dest, &Cancel::new(), |out| {
        let length = io::copy(&mut reader, out).io()?;
        if length != info.size_bytes {
            return Err(error(ErrorKind::Io, "备份文件大小发生变化"));
        }
        Ok(())
    })
}
pub(crate) fn maintain(store: &Store) -> Result<Option<BackupInfo>> {
    let automatic: Vec<_> = backups(store)?
        .into_iter()
        .filter(|f| matches!(f.kind, BackupKind::Automatic))
        .collect();
    let new = if automatic
        .first()
        .is_none_or(|b| now() - b.modified >= 86400)
    {
        let info = backup(store, true)?;
        for old in automatic.iter().skip(6) {
            fs::remove_file(store.dir.join("backups").join(&old.name)).io()?;
        }
        Some(info)
    } else {
        None
    };
    store.db.execute("DELETE FROM operation_logs WHERE action IN ('保存一级评论断点','保存二级评论断点') AND
        (time < ?1 OR id < coalesce((SELECT id FROM operation_logs WHERE action IN ('保存一级评论断点','保存二级评论断点') ORDER BY id DESC LIMIT 1 OFFSET 9999),0))",[now()-30*86400]).storage()?;
    Ok(new)
}

pub(crate) fn check_cancel(cancel: &Cancel) -> Result<()> {
    if cancel.is_cancelled() {
        Err(error(ErrorKind::Cancelled, "操作已取消"))
    } else {
        Ok(())
    }
}
pub(crate) fn atomic_file<T>(
    dest: &Path,
    cancel: &Cancel,
    write: impl FnOnce(&mut File) -> Result<T>,
) -> Result<T> {
    check_cancel(cancel)?;
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let tmp = parent.join(format!(".biliguard-{}.tmp", hex::encode(random::<12>()?)));
    let mut file = create_private(&tmp).io()?;
    let result = write(&mut file).and_then(|value| {
        file.sync_all().io()?;
        check_cancel(cancel)?;
        Ok(value)
    });
    drop(file);
    let result = result.and_then(|value| fs::rename(&tmp, dest).io().map(|_| value));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub(crate) fn validate_export_destination(store: &Store, dest: &Path) -> Result<()> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .io()?;
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| error(ErrorKind::InvalidInput, "导出文件名无效"))?;
    if parent == store.dir
        && [
            "biliguard.db",
            "biliguard.db-wal",
            "biliguard.db-shm",
            "instance.lock",
            "session.key",
        ]
        .iter()
        .any(|v| name.eq_ignore_ascii_case(v))
    {
        return Err(error(ErrorKind::InvalidInput, "导出不能替换应用的数据文件"));
    }
    if parent.starts_with(store.dir.join("backups")) {
        return Err(error(
            ErrorKind::InvalidInput,
            "请选择备份目录以外的导出位置",
        ));
    }
    Ok(())
}
