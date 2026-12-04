use std::sync::Mutex;

use norelly_domain::calendar::agenda::CalendarId;
use norelly_domain::calendar::itip::PartStat;
use norelly_domain::calendar::remote::scheduling::InvitationRoute;
use norelly_domain::ports::CalendarSyncStore;
use norelly_test_support::caldav_server::CalDavModel;
use norelly_test_support::calendar_contracts::{
    FakeCalendarCodec, SAMPLE_INVITATION, sample_invitation,
};
use norelly_test_support::calendar_scheduling_contracts::server_scheduled_calendar;
use norelly_test_support::calendar_store_contracts::InMemoryCalendarStore;
use norelly_test_support::calendar_sync_contracts::{
    FakeCalDavClient, credentials, sample_settings,
};

use super::*;

const BOB: &str = "bob@example.org";
const INBOX: &str = "/dav/calendars/u/inbox/";

fn account() -> AccountId {
    AccountId::new(2).unwrap_or_else(|e| panic!("{e}"))
}

fn bob() -> Vec<EmailAddress> {
    vec![EmailAddress::parse(BOB).unwrap_or_else(|e| panic!("{e}"))]
}

struct World {
    model: Arc<Mutex<CalDavModel>>,
    client: FakeCalDavClient,
    calendars: InMemoryCalendarStore,
    codec: Arc<FakeCalendarCodec>,
}

impl World {
    /// Bob : agenda principal relié à un agenda en ligne dont le serveur
    /// envoie ses invitations.
    async fn new() -> Self {
        let model = Arc::new(Mutex::new(CalDavModel::new()));
        {
            let mut m = model.lock().unwrap_or_else(|e| panic!("{e}"));
            m.add_calendar("/dav/calendars/u/home/", "Maison", true, true);
            m.enable_scheduling("u", BOB);
        }
        let calendars = InMemoryCalendarStore::default();
        server_scheduled_calendar(&calendars, account(), BOB).await;
        Self {
            client: FakeCalDavClient::new(Arc::clone(&model), BOB, "secret"),
            model,
            calendars,
            codec: Arc::new(FakeCalendarCodec::new(
                SAMPLE_INVITATION.as_bytes().to_vec(),
                sample_invitation(),
            )),
        }
    }

    fn deposit(&self, name: &str, data: &str) {
        self.model
            .lock()
            .unwrap_or_else(|e| panic!("{e}"))
            .put(&format!("{INBOX}{name}"), data);
    }

    fn inbox(&self) -> Vec<(String, String)> {
        self.model
            .lock()
            .unwrap_or_else(|e| panic!("{e}"))
            .list(INBOX)
    }

    async fn process(&self) -> InboxReport {
        ProcessServerInbox {
            client: &self.client,
            calendars: &self.calendars,
            codec: self.codec.clone(),
        }
        .execute(
            account(),
            &bob(),
            &sample_settings(BOB),
            &credentials(BOB, "secret"),
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"))
    }
}

#[tokio::test]
async fn voie_des_invitations_d_une_reunion() {
    let w = World::new().await;
    let online = w
        .calendars
        .remote_calendars(account())
        .await
        .unwrap_or_else(|e| panic!("{e}"))[0]
        .calendar;
    let route = |calendar, sender: &str| {
        let sender = EmailAddress::parse(sender).unwrap_or_else(|e| panic!("{e}"));
        let calendars = &w.calendars;
        async move {
            MeetingInvitationRoute { store: calendars }
                .execute(calendar, &sender)
                .await
                .unwrap_or_else(|e| panic!("{e}"))
        }
    };
    assert_eq!(route(online, BOB).await, InvitationRoute::Server);
    assert_eq!(
        route(online, "carol@example.net").await,
        InvitationRoute::Mail
    );
    let local = CalendarId::new(999).unwrap_or_else(|| panic!("id"));
    assert_eq!(route(local, BOB).await, InvitationRoute::Mail);
}

#[tokio::test]
async fn envoi_par_le_serveur_lu_et_memorise() {
    let w = World::new().await;
    w.calendars
        .save_scheduling(account(), &ServerScheduling::default())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    let found = RefreshServerScheduling {
        client: &w.client,
        store: &w.calendars,
    }
    .execute(
        account(),
        &sample_settings(BOB),
        &credentials(BOB, "secret"),
    )
    .await
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(found.sends_for(&bob()[0]), "{found:?}");
    assert_eq!(
        w.calendars
            .scheduling(account())
            .await
            .unwrap_or_else(|e| panic!("{e}")),
        Some(found)
    );
}

#[tokio::test]
async fn invitation_deposee_par_le_serveur_traitee_puis_supprimee() {
    let w = World::new().await;
    w.deposit("invitation.ics", SAMPLE_INVITATION);
    w.deposit("illisible.ics", "pas du iCalendar");
    let report = w.process().await;
    assert_eq!(
        report,
        InboxReport {
            applied: 1,
            removed: 2
        }
    );
    // Comme une invitation reçue par mail : en attente dans l'agenda.
    let entry = w
        .calendars
        .account_object(account(), "revue@norelly.test")
        .await
        .unwrap_or_else(|e| panic!("{e}"))
        .unwrap_or_else(|| panic!("invitation absente de l'agenda"));
    assert_eq!(
        entry.object.master().and_then(|e| e.invitation_state()),
        Some(PartStat::NeedsAction)
    );
    assert!(w.inbox().is_empty(), "boîte du serveur vidée");
    // Déjà traitée : rien de plus.
    assert_eq!(w.process().await, InboxReport::default());
}

#[tokio::test]
async fn boite_ignoree_si_le_serveur_n_envoie_pas() {
    let w = World::new().await;
    w.calendars
        .save_scheduling(account(), &ServerScheduling::default())
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.deposit("invitation.ics", SAMPLE_INVITATION);
    w.client.take_calls();
    assert_eq!(w.process().await, InboxReport::default());
    assert!(w.client.take_calls().is_empty());
    assert_eq!(w.inbox().len(), 1);
}

#[tokio::test]
async fn boite_hors_de_l_origine_du_compte_jamais_lue() {
    let w = World::new().await;
    let elsewhere = ServerScheduling::new(
        true,
        Some(
            norelly_domain::calendar::remote::DavUrl::parse("https://evil.example.net/inbox/")
                .unwrap_or_else(|e| panic!("{e}")),
        ),
        w.calendars
            .scheduling(account())
            .await
            .unwrap_or_else(|e| panic!("{e}"))
            .and_then(|s| s.outbox().cloned()),
        bob(),
    );
    w.calendars
        .save_scheduling(account(), &elsewhere)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    w.deposit("invitation.ics", SAMPLE_INVITATION);
    w.client.take_calls();
    assert_eq!(w.process().await, InboxReport::default());
    assert!(w.client.take_calls().is_empty());
}
