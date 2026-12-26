use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kartaro-secrets-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_secret_goes_to_the_file_and_back() {
    let dir = temp_dir("trip").join("new");
    assert_eq!(read(&dir).unwrap(), Secrets::default());
    for secret in Secret::ALL {
        set(&dir, secret, &format!(" {} \"quoted\"\n", secret.key())).unwrap();
    }
    let secrets = read(&dir).unwrap();
    for secret in Secret::ALL {
        assert_eq!(secrets.get(secret), Some(format!("{} \"quoted\"", secret.key()).as_str()));
    }
    remove(&dir, Secret::NtfyToken).unwrap();
    set(&dir, Secret::NtfyTopic, "").unwrap();
    let secrets = read(&dir).unwrap();
    assert_eq!((secrets.get(Secret::NtfyToken), secrets.get(Secret::NtfyTopic)), (None, None));
    assert!(secrets.get(Secret::TelegramToken).is_some());
    // No temporary file stays.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn an_unknown_key_stays() {
    let dir = temp_dir("unknown");
    std::fs::write(path(&dir), "other = \"kept\"\n").unwrap();
    set(&dir, Secret::NtfyTopic, "topic").unwrap();
    assert!(std::fs::read_to_string(path(&dir)).unwrap().contains("other = \"kept\""));
}

#[test]
fn a_broken_file_gives_an_error_without_its_text_and_stays() {
    let dir = temp_dir("broken");
    for text in ["ntfy_topic = \"ok\"\ntelegram_token = \"hidden-value\n", "ntfy_token = 987654\n"] {
        std::fs::write(path(&dir), text).unwrap();
        for error in [read(&dir).unwrap_err(), set(&dir, Secret::NtfyTopic, "new").unwrap_err()] {
            let error = format!("{error} {error:?}");
            assert!(error.contains("secrets.toml") && error.contains("is not correct"), "{error}");
            assert!(!error.contains("hidden-value") && !error.contains("987654"), "{error}");
        }
        assert_eq!(std::fs::read_to_string(path(&dir)).unwrap(), text);
    }
}

#[test]
fn debug_has_no_value() {
    let mut secrets = Secrets::default();
    secrets.put(Secret::SlackBotToken, "hidden-value");
    let text = format!("{secrets:?} {secrets:#?}");
    assert!(text.contains("slack_bot_token") && !text.contains("hidden-value"), "{text}");
}

#[cfg(unix)]
#[test]
fn only_the_user_can_read_the_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let mode = || std::fs::metadata(path(&dir)).unwrap().permissions().mode() & 0o777;
    set(&dir, Secret::NtfyTopic, "topic").unwrap();
    assert_eq!(mode(), 0o600);
    for correct in [read, |dir: &Path| set(dir, Secret::NtfyToken, "t").and_then(|()| read(dir))] {
        std::fs::set_permissions(path(&dir), std::fs::Permissions::from_mode(0o644)).unwrap();
        correct(&dir).unwrap();
        assert_eq!(mode(), 0o600);
    }
}

#[test]
fn the_backup_does_not_copy_the_secrets() {
    let dir = temp_dir("backup");
    let db = dir.join("kartaro.db");
    crate::Service::open(&db).unwrap();
    set(&dir, Secret::NtfyTopic, "topic").unwrap();
    crate::backup::daily(&db).unwrap();
    let copies: Vec<_> = std::fs::read_dir(crate::backup::dir(&db)).unwrap().map(|e| e.unwrap().path()).collect();
    assert!(!copies.is_empty() && copies.iter().all(|c| c.extension().is_some_and(|e| e == "db")), "{copies:?}");
}
