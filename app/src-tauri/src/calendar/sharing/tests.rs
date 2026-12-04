use norelly_domain::calendar::agenda::{Calendar, CalendarName, CalendarOwner};
use norelly_domain::labels::LabelColor;
use norelly_domain::ports::CalendarStore;

use super::*;
use crate::test_app::{TestApp, test_app};

fn code<T: std::fmt::Debug>(r: Result<T, IpcError>) -> (ErrorCodeDto, Option<FieldDto>) {
    match r {
        Err(e) => (e.code, e.field),
        Ok(v) => panic!("erreur attendue : {v:?}"),
    }
}

async fn local_calendar(t: &TestApp) -> u32 {
    let stored = t
        .state()
        .calendar
        .store
        .create_calendar(
            &Calendar {
                name: CalendarName::new("Perso").unwrap_or_else(|e| panic!("{e}")),
                color: LabelColor::new(0x33, 0x66, 0xcc),
                visible: true,
                owner: CalendarOwner::ThisComputer,
            },
            false,
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    u32::try_from(stored.id.get()).unwrap_or_else(|e| panic!("{e}"))
}

#[tokio::test]
async fn a_calendar_that_is_not_online_cannot_be_shared() {
    let t = test_app().await;
    let local = local_calendar(&t).await;
    let states = calendar_sharing_support(t.state())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        states.contains(&CalendarSharingDto {
            calendar_id: local,
            state: CalendarSharingStateDto::NotOnline,
        }),
        "{states:?}"
    );
    assert_eq!(
        code(calendar_shares(t.state(), local).await),
        (ErrorCodeDto::CalendarShareNotOnline, None)
    );
    assert_eq!(
        code(
            share_calendar(
                t.state(),
                local,
                "bob@example.com".into(),
                ShareAccessDto::Read
            )
            .await
        ),
        (ErrorCodeDto::CalendarShareNotOnline, None)
    );
    assert_eq!(
        code(unshare_calendar(t.state(), local, "mailto:bob@example.com".into()).await),
        (ErrorCodeDto::CalendarShareNotOnline, None)
    );
}

#[tokio::test]
async fn inputs_are_revalidated() {
    let t = test_app().await;
    let local = local_calendar(&t).await;
    assert_eq!(
        code(calendar_shares(t.state(), 0).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Calendar))
    );
    assert_eq!(
        code(
            share_calendar(
                t.state(),
                local,
                "pas une adresse".into(),
                ShareAccessDto::Read
            )
            .await
        ),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Address))
    );
    let account = u32::try_from(t.account.get()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        code(reply_calendar_share(t.state(), 0, "u".into(), true).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Account))
    );
    // Compte sans agenda en ligne : rien à accepter.
    assert_eq!(
        code(reply_calendar_share(t.state(), account, "u".into(), true).await),
        (ErrorCodeDto::CalendarShareNotOnline, None)
    );
}

#[tokio::test]
async fn no_invitation_without_an_online_calendar() {
    let t = test_app().await;
    assert_eq!(
        calendar_share_invitations(t.state())
            .await
            .unwrap_or_else(|e| panic!("{e:?}")),
        Vec::new()
    );
}

#[test]
fn errors_become_codes() {
    use norelly_application::calendar::sharing::SharingError;
    use norelly_domain::calendar::remote::sharing::{ShareError, SharingUnavailable};
    use norelly_domain::ports::CalDavError;
    let cases = [
        (
            SharingError::Unavailable(SharingUnavailable::NotOwner),
            ErrorCodeDto::CalendarShareNotOwner,
        ),
        (
            SharingError::Unavailable(SharingUnavailable::NotSupported),
            ErrorCodeDto::CalendarShareNotSupported,
        ),
        (
            SharingError::Share(ShareError::OwnAddress),
            ErrorCodeDto::CalendarShareOwnAddress,
        ),
        (
            SharingError::Share(ShareError::TooManySharees),
            ErrorCodeDto::CalendarShareTooMany,
        ),
        (
            SharingError::Share(ShareError::UnknownSharee),
            ErrorCodeDto::CalendarShareUnknown,
        ),
        (
            SharingError::UnknownInvitation,
            ErrorCodeDto::CalendarShareUnknown,
        ),
        (
            SharingError::NoPassword,
            ErrorCodeDto::CalendarShareNoPassword,
        ),
        (
            SharingError::Server(CalDavError::Unauthorized),
            ErrorCodeDto::CalendarShareRefused,
        ),
        (SharingError::Refused, ErrorCodeDto::CalendarShareForbidden),
        (
            SharingError::Server(CalDavError::Timeout),
            ErrorCodeDto::CalendarShareUnreachable,
        ),
        (
            SharingError::Server(CalDavError::Certificate("x".into())),
            ErrorCodeDto::CalendarShareCertificate,
        ),
        (
            SharingError::Server(CalDavError::Server(500)),
            ErrorCodeDto::CalendarShareServerError,
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(sharing_error(error.clone()).code, expected, "{error:?}");
    }
}

#[test]
fn an_unnamed_invitation_shows_the_name_rust_will_give() {
    use norelly_domain::address::EmailAddress;
    use norelly_domain::calendar::remote::DavUrl;
    use norelly_domain::calendar::remote::sharing::{InviteUid, ShareDialect, ShareeId};
    let received = ReceivedInvitation {
        account: AccountId::new(3).unwrap_or_else(|e| panic!("{e}")),
        invitation: norelly_domain::calendar::remote::sharing::ShareInvitation {
            uid: InviteUid::parse("u1").unwrap_or_else(|| panic!("uid")),
            dialect: ShareDialect::CalendarServer,
            calendar: DavUrl::parse("https://dav.example.com/dav/calendars/bob/x/")
                .unwrap_or_else(|e| panic!("{e}")),
            sharee: ShareeId::parse("mailto:alice@example.com").unwrap_or_else(|| panic!("id")),
            owner: Some(EmailAddress::parse("bob@example.org").unwrap_or_else(|e| panic!("{e}"))),
            owner_name: "Bob".into(),
            name: String::new(),
            access: ShareAccess::Read,
            status: ShareStatus::Pending,
        },
    };
    let dto = invitation_dto(&received).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(dto.calendar_name, "");
    assert_eq!(dto.fallback_name, "Bob (bob@example.org)");
}
