//! Invitation à une réunion envoyée de bout en bout contre Mailpit (SMTP),
//! en conteneur, avec le stockage réel de la file d'envoi (SQLite) : le
//! message iMIP part par la file du compte, Mailpit le reçoit avec sa
//! partie `text/calendar; method=REQUEST`, son texte lisible et le
//! fichier `invite.ics`.

mod common;

use std::time::Duration;

use common::{TestResult, local, request};
use norelly_application::calendar::imip::SendItip;
use norelly_application::compose::DeliverOutbox;
use norelly_calendar::ICalendarCodec;
use norelly_calendar::JiffTimeZones;
use norelly_domain::address::EmailAddress;
use norelly_domain::calendar::edit::{DraftTimes, EventDraft, new_event};
use norelly_domain::calendar::imip::{DraftParticipants, ItipMail, itip_recipients};
use norelly_domain::calendar::itip::Method;
use norelly_domain::calendar::time::{Date, DateTime, Time, TimeZoneId};
use norelly_domain::compose::draft::Recipient;
use norelly_domain::endpoint::{Host, Security, ServerEndpoint};
use norelly_render::compose::MimeComposer;
use norelly_smtp::SmtpSender;
use norelly_sqlite::compose::SqliteComposeStore;
use norelly_test_support::certs::TestCa;
use norelly_test_support::containers::{
    MAILPIT_HTTP_PORT, MAILPIT_SMTP_PORT, MailpitTls, http_get, start_mailpit_tls, wait_for_port,
};
use norelly_tls::{TlsClientFactory, TrustRoots};

fn address(raw: &str) -> EmailAddress {
    EmailAddress::parse(raw).unwrap_or_else(|_| panic!("{raw}"))
}

#[tokio::test]
async fn invitation_envoyee_par_mailpit() -> TestResult {
    let ca = TestCa::new()?;
    let cert = ca.issue(&["localhost", "127.0.0.1"])?;
    let mailpit = start_mailpit_tls(&cert, MailpitTls::Implicit).await?;
    let http = mailpit.port(MAILPIT_HTTP_PORT).await?;
    wait_for_port(&mailpit.host, http, Duration::from_secs(30)).await?;
    let mut smtp_req = request(&mailpit.host, mailpit.port(MAILPIT_SMTP_PORT).await?);
    smtp_req.endpoint = ServerEndpoint::new(
        Host::parse(&mailpit.host)?,
        mailpit.port(MAILPIT_SMTP_PORT).await?,
        Security::Tls,
    )?;

    let l = local("imip").await;
    let compose = SqliteComposeStore::new(l.db.clone());
    let me = Recipient::new("Norelly", address("norelly@example.com"));
    let zone = TimeZoneId::new("Europe/Paris")?;
    let day = Date::new(2026, 12, 7)?;
    let mut draft = EventDraft::new(
        format!("Réunion d'intégration {}", std::process::id()),
        DraftTimes::Timed {
            start: DateTime::new(day, Time::new(10, 0, 0)?),
            start_zone: zone.clone(),
            end: DateTime::new(day, Time::new(11, 0, 0)?),
            end_zone: zone,
        },
    );
    draft.participants = Some(DraftParticipants {
        organizer: me.clone(),
        attendees: vec![
            Recipient::new("Bob", address("bob@example.com")),
            Recipient::new("", address("carol@example.com")),
        ],
    });
    let object = new_event("integration@norelly", draft, &JiffTimeZones)?;
    let subject = format!("Invitation : intégration {}", std::process::id());
    let to = itip_recipients(Method::Request, &object, me.address());
    let mail = ItipMail::new(
        Method::Request,
        &object,
        me,
        to,
        &subject,
        "Réunion d'intégration\nlundi 7 décembre 2026, 10:00 – 11:00",
    )?;
    let now = 1_800_000_000;
    SendItip {
        codec: &ICalendarCodec,
        composer: &MimeComposer,
        outbox: &compose,
    }
    .execute(l.account, &mail, now)
    .await?;

    let sender = SmtpSender::new(TlsClientFactory::new(TrustRoots::Custom(vec![ca.root()])));
    let report = DeliverOutbox {
        account: l.account,
        outbox: &compose,
        sender: &sender,
    }
    .execute(&smtp_req, now)
    .await?;
    assert_eq!(report.sent.len(), 1, "{report:?}");

    let messages = http_get(&mailpit.host, http, "/api/v1/messages").await?;
    assert!(
        messages.contains(&subject),
        "absent de Mailpit : {messages}"
    );
    assert!(messages.contains("bob@example.com"), "{messages}");
    assert!(messages.contains("carol@example.com"), "{messages}");
    let raw = http_get(&mailpit.host, http, "/api/v1/message/latest/raw").await?;
    for expected in [
        "multipart/mixed",
        "multipart/alternative",
        "text/calendar; charset=utf-8; method=REQUEST",
        "application/ics",
        "invite.ics",
    ] {
        assert!(raw.contains(expected), "{expected} : {raw}");
    }
    Ok(())
}
