use super::*;
use crate::calendar::from_mail::tests::{code, downloaded, link};
use crate::ipc::{ErrorCodeDto, id32};
use crate::test_app::test_app;

#[tokio::test]
async fn the_task_is_prefilled_from_a_message() {
    let t = test_app().await;
    let message = downloaded(&t).await;
    let prefill = prepare_task_from_message(t.state(), message, "De Alice, le 2 juin :".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        prefill,
        TaskFromMailDto {
            title: "Dejeuner jeudi".into(),
            notes: "De Alice, le 2 juin :\n> On se voit jeudi ?".into(),
            mail: Some(link(&t, "m1@example.com")),
        }
    );
    // Attribution assainie comme un texte reçu.
    let prefill = prepare_task_from_message(t.state(), message, "De \u{202E}Alice :".into())
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!prefill.notes.contains('\u{202E}'), "{}", prefill.notes);
    assert!(prefill.notes.contains("Alice :"), "{}", prefill.notes);
}

#[tokio::test]
async fn an_unknown_or_missing_message_is_refused() {
    let t = test_app().await;
    assert_eq!(
        code(prepare_task_from_message(t.state(), 0, String::new()).await),
        (ErrorCodeDto::InvalidInput, Some(FieldDto::Message))
    );
    // Pas encore téléchargé, ou inconnu : introuvable.
    let missing = id32(t.messages[1].get()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        code(prepare_task_from_message(t.state(), missing, String::new()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Message))
    );
    assert_eq!(
        code(prepare_task_from_message(t.state(), 999_999, String::new()).await),
        (ErrorCodeDto::NotFound, Some(FieldDto::Message))
    );
}
