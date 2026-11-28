#![cfg(feature = "full")]

use missive::providers::TlsMode;
use missive::{
    AmazonSesConfig, EmailClient, JmapAuthConfig, JmapConfig, MailError, MailerConfig,
    ResendConfig, SmtpConfig,
};
use std::collections::HashMap;

fn env(pairs: &[(&str, &str)]) -> impl FnMut(&str) -> Option<String> {
    let vars: HashMap<String, String> = pairs
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
        .collect();

    move |key| vars.get(key).cloned()
}

#[test]
fn resend_config_validates_required_api_key() {
    let error = ResendConfig::new("").unwrap_err();

    assert!(error.to_string().contains("RESEND_API_KEY"));
}

#[test]
fn config_debug_redacts_secrets() {
    let configs = [
        format!(
            "{:?}",
            MailerConfig::Resend(ResendConfig::new("resend-secret").unwrap())
        ),
        format!(
            "{:?}",
            AmazonSesConfig {
                region: "us-east-1".into(),
                access_key: "aws-access-secret".into(),
                secret: "aws-secret".into(),
            }
        ),
        format!(
            "{:?}",
            JmapAuthConfig::BearerToken("jmap-bearer-secret".into())
        ),
        format!(
            "{:?}",
            JmapAuthConfig::Basic {
                username: "user".into(),
                password: "jmap-password-secret".into(),
            }
        ),
    ];

    for debug in configs {
        assert!(debug.contains("[REDACTED]"), "{debug}");
        for secret in [
            "resend-secret",
            "aws-access-secret",
            "aws-secret",
            "jmap-bearer-secret",
            "jmap-password-secret",
        ] {
            assert!(!debug.contains(secret), "{debug}");
        }
    }
}

#[test]
fn jmap_config_propagates_invalid_authentication() {
    let config = MailerConfig::Jmap(JmapConfig {
        url: "https://jmap.example.com".into(),
        auth: JmapAuthConfig::BearerToken(String::new()),
    });

    assert!(matches!(
        config.into_mailer(),
        Err(MailError::Configuration(_))
    ));
}

#[test]
fn mailer_config_from_env_prefers_explicit_provider() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "sendgrid"),
        ("RESEND_API_KEY", "re_123"),
        ("SENDGRID_API_KEY", "sg_123"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "sendgrid");
}

#[test]
fn mailer_config_from_env_documents_auto_detection_order() {
    let config = MailerConfig::from_env_with(env(&[
        ("RESEND_API_KEY", "re_123"),
        ("SENDGRID_API_KEY", "sg_123"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "resend");
}

#[test]
fn mailer_config_from_env_accepts_explicit_mailjet_provider() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "mailjet"),
        ("MAILJET_API_KEY", "mj_api"),
        ("MAILJET_SECRET_KEY", "mj_secret"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "mailjet");
}

#[test]
fn mailer_config_from_env_auto_detects_mailjet_credentials() {
    let config = MailerConfig::from_env_with(env(&[
        ("MAILJET_API_KEY", "mj_api"),
        ("MAILJET_SECRET_KEY", "mj_secret"),
    ]))
    .unwrap();

    assert_eq!(config.provider_name(), "mailjet");
}

#[test]
fn mailer_config_from_env_requires_mailjet_secret_key() {
    let error = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "mailjet"),
        ("MAILJET_API_KEY", "mj_api"),
    ]))
    .unwrap_err();

    assert!(error.to_string().contains("MAILJET_SECRET_KEY"));
}

#[test]
fn smtp_config_from_env_parses_tls_mode() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_TLS", "none"),
    ]))
    .unwrap();

    if let MailerConfig::Smtp(config) = config {
        assert_eq!(config.tls, TlsMode::None);
    } else {
        panic!("expected smtp config");
    }
}

#[test]
fn smtp_config_from_env_rejects_opportunistic_tls() {
    let error = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_TLS", "opportunistic"),
    ]))
    .unwrap_err();

    assert!(error.to_string().contains("silently downgrade TLS"));
}

#[test]
fn smtp_config_new_defaults_to_implicit_tls_on_port_465() {
    let config = SmtpConfig::new("smtp.example.com", 465).unwrap();

    assert_eq!(config.port, 465);
    assert_eq!(config.tls, TlsMode::Tls);
}

#[test]
fn smtp_config_new_defaults_to_starttls_on_port_587() {
    let config = SmtpConfig::new("smtp.example.com", 587).unwrap();

    assert_eq!(config.port, 587);
    assert_eq!(config.tls, TlsMode::StartTls);
}

#[test]
fn smtp_config_from_env_defaults_to_implicit_tls_on_port_465() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_PORT", "465"),
    ]))
    .unwrap();

    let MailerConfig::Smtp(config) = config else {
        panic!("expected smtp config");
    };
    assert_eq!(config.port, 465);
    assert_eq!(config.tls, TlsMode::Tls);
}

#[test]
fn smtp_config_from_env_defaults_to_starttls_on_port_587() {
    for pairs in [
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PORT", "587"),
        ][..],
    ] {
        let config = MailerConfig::from_env_with(env(pairs)).unwrap();

        let MailerConfig::Smtp(config) = config else {
            panic!("expected smtp config");
        };
        assert_eq!(config.port, 587);
        assert_eq!(config.tls, TlsMode::StartTls);
    }
}

#[test]
fn smtp_config_from_env_respects_explicit_tls_override_on_port_465() {
    for (tls_value, expected) in [("none", TlsMode::None), ("starttls", TlsMode::StartTls)] {
        let config = MailerConfig::from_env_with(env(&[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PORT", "465"),
            ("SMTP_TLS", tls_value),
        ]))
        .unwrap();

        let MailerConfig::Smtp(config) = config else {
            panic!("expected smtp config");
        };
        assert_eq!(config.port, 465);
        assert_eq!(config.tls, expected);
    }
}

#[test]
fn smtp_config_from_env_maps_required_tls_per_port() {
    for (port, tls_value, expected) in [
        ("465", "required", TlsMode::Tls),
        ("465", "true", TlsMode::Tls),
        ("587", "required", TlsMode::StartTls),
        ("587", "true", TlsMode::StartTls),
    ] {
        let config = MailerConfig::from_env_with(env(&[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PORT", port),
            ("SMTP_TLS", tls_value),
        ]))
        .unwrap();

        let MailerConfig::Smtp(config) = config else {
            panic!("expected smtp config");
        };
        assert_eq!(config.tls, expected);
    }
}

#[test]
fn smtp_config_from_env_rejects_username_without_password() {
    for pairs in [
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", "alice"),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", ""),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", "alice"),
            ("SMTP_PASSWORD", ""),
        ][..],
    ] {
        let error = MailerConfig::from_env_with(env(pairs)).unwrap_err();

        assert!(matches!(error, MailError::Configuration(_)));
        let message = error.to_string();
        assert!(message.contains("SMTP_USERNAME"), "{message}");
        assert!(message.contains("SMTP_PASSWORD"), "{message}");
        assert!(!message.contains("alice"), "{message}");
    }
}

#[test]
fn smtp_config_from_env_rejects_password_without_username() {
    for pairs in [
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PASSWORD", "fake-smtp-secret"),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_PASSWORD", ""),
        ][..],
        &[
            ("EMAIL_PROVIDER", "smtp"),
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USERNAME", ""),
            ("SMTP_PASSWORD", "fake-smtp-secret"),
        ][..],
    ] {
        let error = MailerConfig::from_env_with(env(pairs)).unwrap_err();

        assert!(matches!(error, MailError::Configuration(_)));
        let message = error.to_string();
        assert!(message.contains("SMTP_USERNAME"), "{message}");
        assert!(message.contains("SMTP_PASSWORD"), "{message}");
        assert!(!message.contains("fake-smtp-secret"), "{message}");
    }
}

#[test]
fn smtp_config_from_env_rejects_both_blank_credentials() {
    let error = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_USERNAME", ""),
        ("SMTP_PASSWORD", ""),
    ]))
    .unwrap_err();

    assert!(matches!(error, MailError::Configuration(_)));
    let message = error.to_string();
    assert!(message.contains("SMTP_USERNAME"), "{message}");
    assert!(message.contains("SMTP_PASSWORD"), "{message}");
}

#[test]
fn smtp_config_from_env_accepts_complete_credentials_and_redacts_password() {
    let config = MailerConfig::from_env_with(env(&[
        ("EMAIL_PROVIDER", "smtp"),
        ("SMTP_HOST", "smtp.example.com"),
        ("SMTP_PORT", "465"),
        ("SMTP_USERNAME", "alice"),
        ("SMTP_PASSWORD", "fake-smtp-secret"),
    ]))
    .unwrap();

    let debug = format!("{config:?}");
    assert!(debug.contains("[REDACTED]"), "{debug}");
    assert!(!debug.contains("fake-smtp-secret"), "{debug}");

    let mailer = config.into_mailer().unwrap();
    assert_eq!(mailer.provider_name(), "smtp");
}

#[test]
fn smtp_config_into_mailer_rejects_username_without_password() {
    for (username, password) in [
        (Some("alice".into()), None),
        (Some(String::new()), None),
        (Some("alice".into()), Some(String::new())),
    ] {
        let mut config = SmtpConfig::new("smtp.example.com", 587).unwrap();
        config.username = username;
        config.password = password;

        let error = MailerConfig::Smtp(config).into_mailer().err().unwrap();
        assert!(matches!(error, MailError::Configuration(_)));
        let message = error.to_string();
        assert!(message.contains("SMTP_USERNAME"), "{message}");
        assert!(message.contains("SMTP_PASSWORD"), "{message}");
        assert!(!message.contains("alice"), "{message}");
    }
}

#[test]
fn smtp_config_into_mailer_rejects_password_without_username() {
    for (username, password) in [
        (None, Some("fake-smtp-secret".into())),
        (None, Some(String::new())),
        (Some(String::new()), Some("fake-smtp-secret".into())),
    ] {
        let mut config = SmtpConfig::new("smtp.example.com", 587).unwrap();
        config.username = username;
        config.password = password;

        let error = MailerConfig::Smtp(config).into_mailer().err().unwrap();
        assert!(matches!(error, MailError::Configuration(_)));
        let message = error.to_string();
        assert!(message.contains("SMTP_USERNAME"), "{message}");
        assert!(message.contains("SMTP_PASSWORD"), "{message}");
        assert!(!message.contains("fake-smtp-secret"), "{message}");
    }
}

#[test]
fn smtp_config_into_mailer_rejects_both_blank_credentials() {
    let mut config = SmtpConfig::new("smtp.example.com", 587).unwrap();
    config.username = Some(String::new());
    config.password = Some(String::new());

    let error = MailerConfig::Smtp(config).into_mailer().err().unwrap();
    assert!(matches!(error, MailError::Configuration(_)));
    let message = error.to_string();
    assert!(message.contains("SMTP_USERNAME"), "{message}");
    assert!(message.contains("SMTP_PASSWORD"), "{message}");
}

#[test]
fn email_client_from_env_with_is_testable_without_process_env_mutation() {
    let client = EmailClient::from_env_with(env(&[
        ("EMAIL_PROVIDER", "local"),
        ("EMAIL_FROM", "noreply@example.com"),
    ]))
    .unwrap();

    assert_eq!(client.mailer().provider_name(), "local");
}

#[test]
fn local_env_mailer_does_not_publish_global_preview_storage() {
    let _mailer = MailerConfig::Local.into_mailer().unwrap();

    #[allow(deprecated)]
    let storage = missive::local_storage();
    assert!(storage.is_none());
}
