use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use chrono::{TimeZone, Utc};
use indoc::{formatdoc, indoc};
use rstest::rstest;
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::commands::agent::store::AgentProposal;
use crate::commands::agent::types::{Engine, Session};
use crate::commands::agent::watch_web::messages::{
    RouteLoaders, routes_with_proposals_and_peer_out_messages,
};

const TIMESTAMP: &str = "2026-01-02T03:04:05+00:00";

const CHOSEN: &str = indoc! {"
    proposal-4 Pick a format chose Format A

    Keep it simple."};

const NONE_FITS: &str = indoc! {"
    proposal-4 Pick a format: none of the options fit. Propose another option.

    Try another one."};

const LONG_COMMENT: &str = indoc! {"
    First line.
    Second line.

    - a list item
    - another one"};

const WITH_LONG_COMMENT: &str = indoc! {"
    proposal-4 Pick a format chose Format A

    First line.
    Second line.

    - a list item
    - another one"};

const PEER_MESSAGE: &str = indoc! {"
    <peer-message>
    - From session_id: fixture-peer-session

    proposal-4 Pick a format chose Format A
    </peer-message>"};

fn options() -> Value {
    json!([{
        "label": "Format A",
        "description": null,
        "pros": [],
        "cons": [],
        "recommended": false
    }])
}

fn card(title: &str, answer: &Value) -> Value {
    json!({
        "type": "proposal",
        "seq": 4,
        "title": title,
        "summary": null,
        "options": options(),
        "answer": answer,
        "resolved": true,
        "resolution": null,
        "comment": null
    })
}

fn user_record(id: &str, text: &str) -> Value {
    json!({
        "type": "user",
        "uuid": id,
        "parentUuid": null,
        "origin": {"kind": "human"},
        "timestamp": TIMESTAMP,
        "message": {"content": text}
    })
}

fn user_message(id: &str, text: &str) -> Value {
    json!({
        "type": "user",
        "id": id,
        "rewindId": id,
        "text": text,
        "timestamp": TIMESTAMP
    })
}

/// Reads the conversation of a session whose only proposal is `proposal-4`, answered.
async fn response(title: &str, answer: &Value, records: &[Value]) -> (StatusCode, Value) {
    let directory = tempfile::tempdir().unwrap();
    let transcript_path = directory.path().join("fixture-session.jsonl");
    let transcript = records
        .iter()
        .map(|record| format!("{record}\n"))
        .collect::<String>();
    std::fs::write(&transcript_path, transcript).unwrap();
    let mut session: Session = serde_json::from_value(json!({
        "session_id": "fixture-session",
        "cwd": "/fixture/project",
        "status": "ended",
        "created_at": "2026-01-01T00:00:00Z",
        "updated_at": "2026-01-01T00:00:00Z",
        "last_message": null,
    }))
    .unwrap();
    session.engine = Engine::Claude;
    session.transcript_path = Some(transcript_path);
    let created_at = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).single().unwrap();
    let proposal = AgentProposal {
        session_id: "fixture-session".to_owned(),
        seq: 4,
        body: json!({"title": title, "summary": null, "options": options()}).to_string(),
        created_at,
        answer: Some(answer.to_string()),
        resolved_at: Some(created_at),
        resolution: None,
        withdrawal_reason: None,
        comment: None,
    };
    let router = routes_with_proposals_and_peer_out_messages(
        move |id| Ok((id == "fixture-session").then(|| session.clone())),
        |_| Ok(None),
        RouteLoaders::new(
            |_| Ok(Vec::new()),
            |_| Ok(Vec::new()),
            |_, _| Ok(()),
            move |_| Ok(vec![proposal.clone()]),
        ),
    );
    let response = router
        .oneshot(
            Request::builder()
                .uri("/sessions/fixture-session/messages")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

fn conversation(messages: Vec<Value>) -> Value {
    json!({
        "total": messages.len(),
        "messages": messages,
        "backgroundTasks": [],
        "start": 0,
        "hasUnansweredProposal": false,
        "activeQuestionIndex": null
    })
}

#[rstest]
#[case::chosen_option(
    "Pick a format",
    json!({"choice": 0, "comment": "Keep it simple."}),
    CHOSEN,
    Some((json!("Format A"), json!("Keep it simple."))),
)]
#[case::no_option_fits(
    "Pick a format",
    json!({"choice": null, "comment": "Try another one."}),
    NONE_FITS,
    Some((Value::Null, json!("Try another one."))),
)]
#[case::no_comment(
    "Pick a format",
    json!({"choice": 0, "comment": null}),
    "proposal-4 Pick a format chose Format A",
    Some((json!("Format A"), Value::Null)),
)]
#[case::blank_comment(
    "Pick a format",
    json!({"choice": 0, "comment": "  "}),
    "proposal-4 Pick a format chose Format A",
    Some((json!("Format A"), Value::Null)),
)]
#[case::multiline_comment(
    "Pick a format",
    json!({"choice": 0, "comment": LONG_COMMENT}),
    WITH_LONG_COMMENT,
    Some((json!("Format A"), json!(LONG_COMMENT))),
)]
#[case::title_containing_chose(
    "Keep the format we chose",
    json!({"choice": 0, "comment": null}),
    "proposal-4 Keep the format we chose chose Format A",
    Some((json!("Format A"), Value::Null)),
)]
#[case::another_label(
    "Pick a format",
    json!({"choice": 0, "comment": null}),
    "proposal-4 Pick a format chose Format B",
    None,
)]
#[case::first_line_goes_on(
    "Pick a format",
    json!({"choice": 0, "comment": null}),
    "proposal-4 Pick a format chose Format A today",
    None,
)]
#[case::own_text_starting_alike(
    "Pick a format",
    json!({"choice": 0, "comment": null}),
    "proposal-4 needs another look.",
    None,
)]
#[case::no_such_record(
    "Pick a format",
    json!({"choice": 0, "comment": null}),
    "proposal-9 Pick a format chose Format A",
    None,
)]
#[tokio::test]
async fn adds_the_parts_of_an_answer_to_the_message_that_sent_it(
    #[case] title: &str,
    #[case] answer: Value,
    #[case] text: &str,
    #[case] expected: Option<(Value, Value)>,
) {
    let actual = response(title, &answer, &[user_record("fixture-message", text)]).await;

    let mut message = user_message("fixture-message", text);
    if let Some((choice, comment)) = expected {
        message["proposalAnswer"] =
            json!({"seq": 4, "title": title, "choice": choice, "comment": comment});
    }
    assert_eq!(
        actual,
        (
            StatusCode::OK,
            conversation(vec![card(title, &answer), message]),
        ),
    );
}

#[tokio::test]
async fn gives_the_images_of_an_answer_comment_to_its_message() {
    // An escaped destination is listed without reading or copying any file.
    let comment = indoc! {r"
        See this.

        ![shot](/fixture/sample\.png)"};
    let answer = json!({"choice": 0, "comment": comment});
    let text = formatdoc! {"
        proposal-4 Pick a format chose Format A

        {comment}

        Attached file(s):
        - /fixture/sample.png"};

    let actual = response(
        "Pick a format",
        &answer,
        &[user_record("fixture-message", &text)],
    )
    .await;

    let mut message = user_message("fixture-message", &text);
    message["proposalAnswer"] =
        json!({"seq": 4, "title": "Pick a format", "choice": "Format A", "comment": comment});
    let mut expected = conversation(vec![card("Pick a format", &answer), message]);
    let sources = json!({r"/fixture/sample\.png": null});
    expected["messageImageSources"] = json!({"0": sources, "1": sources});
    assert_eq!(actual, (StatusCode::OK, expected));
}

const CSV: &str = "- /fixture/00000000-0000-4000-8000-000000000001~file~sample.csv";
const LOG: &str = "- /fixture/00000000-0000-4000-8000-000000000002~file~sample.log";
const PNG: &str = "- /fixture/00000000-0000-4000-8000-000000000003~image~shot.png";
const PREVIEW: &str =
    "![shot.png](/api/images/00000000-0000-4000-8000-000000000003~image~shot.png)";

#[rstest]
#[case::files_alone(
    None,
    formatdoc! {"
        Attached file(s):
        {CSV}
        {LOG}"},
    json!(["sample.csv", "sample.log"]),
)]
#[case::image_and_file(
    Some(PREVIEW.to_owned()),
    formatdoc! {"
        Attached file(s):
        {PNG}
        {CSV}"},
    json!(["sample.csv"]),
)]
#[case::image_alone(
    Some(PREVIEW.to_owned()),
    formatdoc! {"
        Attached file(s):
        {PNG}"},
    Value::Null,
)]
#[case::comment_and_file(
    Some("Keep it simple.".to_owned()),
    formatdoc! {"
        Keep it simple.

        Attached file(s):
        {CSV}"},
    json!(["sample.csv"]),
)]
#[case::list_written_in_the_comment(
    Some(formatdoc! {"
        See this.

        Attached file(s):
        {CSV}"}),
    formatdoc! {"
        See this.

        Attached file(s):
        {CSV}"},
    Value::Null,
)]
#[case::list_in_the_comment_before_the_attached_one(
    Some(formatdoc! {"
        See this.

        Attached file(s):
        {LOG}"}),
    formatdoc! {"
        See this.

        Attached file(s):
        {LOG}

        Attached file(s):
        {CSV}"},
    json!(["sample.csv"]),
)]
#[case::japanese_name_with_spaces(
    None,
    formatdoc! {"
        Attached file(s):
        - /fixture/00000000-0000-4000-8000-000000000001~file~議事録（第 3 回）　最終 版.pdf"},
    json!(["議事録（第 3 回）　最終 版.pdf"]),
)]
#[tokio::test]
async fn names_the_files_attached_to_an_answer(
    #[case] comment: Option<String>,
    #[case] sent_after_heading: String,
    #[case] files: Value,
) {
    let answer = json!({"choice": 0, "comment": comment});
    let text = formatdoc! {"
        proposal-4 Pick a format chose Format A

        {sent_after_heading}"};

    let actual = response(
        "Pick a format",
        &answer,
        &[user_record("fixture-message", &text)],
    )
    .await;

    let mut message = user_message("fixture-message", &text);
    message["proposalAnswer"] =
        json!({"seq": 4, "title": "Pick a format", "choice": "Format A", "comment": comment});
    if !files.is_null() {
        message["proposalAnswer"]["files"] = files;
    }
    assert_eq!(
        actual,
        (
            StatusCode::OK,
            conversation(vec![card("Pick a format", &answer), message]),
        ),
    );
}

#[tokio::test]
async fn adds_the_parts_of_an_answer_that_is_not_read_yet() {
    let answer = json!({"choice": 0, "comment": "Keep it simple."});
    let text = formatdoc! {"
        {CHOSEN}

        Attached file(s):
        {CSV}"};
    let records = [
        user_record("fixture-request", "Suggest a format."),
        json!({
            "type": "queue-operation",
            "operation": "enqueue",
            "timestamp": TIMESTAMP,
            "content": text
        }),
    ];

    let actual = response("Pick a format", &answer, &records).await;

    assert_eq!(
        actual,
        (
            StatusCode::OK,
            conversation(vec![
                card("Pick a format", &answer),
                user_message("fixture-request", "Suggest a format."),
                json!({
                    "type": "queued_user",
                    "content": [{"type": "text", "text": text}],
                    "timestamp": TIMESTAMP,
                    "proposalAnswer": {
                        "seq": 4,
                        "title": "Pick a format",
                        "choice": "Format A",
                        "comment": "Keep it simple.",
                        "files": ["sample.csv"]
                    }
                }),
            ]),
        ),
    );
}

#[tokio::test]
async fn leaves_a_message_from_another_session_as_it_is() {
    let answer = json!({"choice": 0, "comment": null});
    let records = [json!({
        "type": "user",
        "origin": {"kind": "peer", "from": "fixture-peer-session"},
        "timestamp": TIMESTAMP,
        "message": {"content": PEER_MESSAGE}
    })];

    let actual = response("Pick a format", &answer, &records).await;

    assert_eq!(
        actual,
        (
            StatusCode::OK,
            conversation(vec![
                card("Pick a format", &answer),
                json!({
                    "type": "peer",
                    "direction": "from",
                    "session_id": "fixture-peer-session",
                    "content": [{"type": "text", "text": "proposal-4 Pick a format chose Format A"}],
                    "timestamp": TIMESTAMP
                }),
            ]),
        ),
    );
}
