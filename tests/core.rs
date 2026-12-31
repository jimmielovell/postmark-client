use fake::Fake;
use fake::faker::internet::en::SafeEmail;
use fake::faker::lorem::en::Sentence;
use postmark_client::{
    Attachment, Client, ClientError, Email, MAX_BATCH_SIZE, OutboundEmailBody, SecretString,
    StatusCode, TrackLink, Url,
};
use serde_json::json;
use std::time::Duration;
use wiremock::matchers::{any, header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn build_outbound_email_body() -> OutboundEmailBody {
    let to = Email::parse(SafeEmail().fake::<String>().as_str()).unwrap();
    OutboundEmailBody::builder(to)
        .subject(Sentence(1..2).fake::<String>())
        .html_body("<p>HTML Content</p>")
        .text_body(Sentence(1..10).fake::<String>())
        .build()
        .unwrap()
}

fn email_client(base_url: &str, timeout: Duration) -> Client {
    let base_url = Url::parse(base_url).expect("Failed to parse base uri");

    Client::builder()
        .base_url(base_url)
        .sender(Email::parse("sender@example.com").unwrap())
        .auth_token(SecretString::from("test-server-token"))
        .timeout(timeout)
        .build()
        .unwrap()
}

fn ok_response_json(to: &str, message_id: &str) -> serde_json::Value {
    json!({
        "To": to,
        "SubmittedAt": "2026-06-06T12:00:00Z",
        "MessageID": message_id,
        "ErrorCode": 0,
        "Message": "OK"
    })
}

#[tokio::test]
async fn send_email_sends_expected_headers_and_wire_payload() {
    let mock_server = MockServer::start().await;
    let client = email_client(&mock_server.uri(), Duration::from_secs(2));

    let attachment = Attachment::builder()
        .name("hello.txt")
        .content(b"hello world".to_vec())
        .content_type("text/plain")
        .build()
        .unwrap();

    let body = OutboundEmailBody::builder(Email::parse("to1@example.com").unwrap())
        .add_to(Email::parse("to2@example.com").unwrap())
        .subject("Greetings")
        .html_body("<p>Hello</p>")
        .text_body("Hello")
        .cc(vec![
            Email::parse("cc1@example.com").unwrap(),
            Email::parse("cc2@example.com").unwrap(),
        ])
        .bcc(vec![Email::parse("bcc@example.com").unwrap()])
        .reply_to(Email::parse("reply@example.com").unwrap())
        .tag("welcome")
        .add_metadata("env", "staging")
        .track_opens(false)
        .track_links(TrackLink::HtmlOnly)
        .attachments(vec![attachment])
        .build()
        .unwrap();

    Mock::given(header("X-Postmark-Server-Token", "test-server-token"))
        .and(header("Accept", "application/json"))
        .and(header("Content-Type", "application/json"))
        .and(path("/email"))
        .and(method("POST"))
        .and(FullEmailBodyMatcher)
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(ok_response_json("to1@example.com, to2@example.com", "msg-123")),
        )
        .expect(1)
        .mount(&mock_server)
        .await;

    let response = client.send(&body).await.expect("send should succeed");
    assert!(response.is_ok());
    assert_eq!(response.error_code(), 0);
    assert_eq!(response.message(), "OK");
    assert_eq!(response.message_id(), Some("msg-123"));
    assert_eq!(response.to(), Some("to1@example.com, to2@example.com"));
    assert_eq!(response.submitted_at(), Some("2026-06-06T12:00:00Z"));
}

#[tokio::test]
async fn send_email_preserves_base_url_path_prefix() {
    let mock_server = MockServer::start().await;
    let prefixed_uri = format!("{}/proxy/postmark", mock_server.uri());
    let client = email_client(&prefixed_uri, Duration::from_secs(2));

    Mock::given(path("/proxy/postmark/email"))
        .and(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(ok_response_json("recipient@example.com", "msg-prefix")),
        )
        .expect(1)
        .mount(&mock_server)
        .await;

    let response = client
        .send(&build_outbound_email_body())
        .await
        .expect("prefixed send should succeed");
    assert_eq!(response.message_id(), Some("msg-prefix"));
}

#[tokio::test]
async fn send_email_returns_authentication_error_on_401() {
    let mock_server = MockServer::start().await;
    let client = email_client(&mock_server.uri(), Duration::from_secs(2));

    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_string(r#"{"ErrorCode":10,"Message":"Bad or missing API token."}"#),
        )
        .expect(1)
        .mount(&mock_server)
        .await;

    let err = client.send(&build_outbound_email_body()).await.unwrap_err();
    match err {
        ClientError::Authentication(msg) => assert!(msg.contains("Bad or missing API token")),
        other => panic!("expected ClientError::Authentication, got {other:?}"),
    }
}

#[tokio::test]
async fn send_email_returns_server_response_error_on_500() {
    let mock_server = MockServer::start().await;
    let client = email_client(&mock_server.uri(), Duration::from_secs(2));

    Mock::given(any())
        .respond_with(ResponseTemplate::new(500).set_body_string("internal error"))
        .expect(1)
        .mount(&mock_server)
        .await;

    let err = client.send(&build_outbound_email_body()).await.unwrap_err();
    match err {
        ClientError::ServerResponse {
            status_code,
            message,
        } => {
            assert_eq!(status_code, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(message, "internal error");
        }
        other => panic!("expected ClientError::ServerResponse, got {other:?}"),
    }
}

#[tokio::test]
async fn send_email_returns_timeout_error_if_server_takes_too_long() {
    let mock_server = MockServer::start().await;
    let timeout = Duration::from_millis(150);
    let client = email_client(&mock_server.uri(), timeout);

    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
        .expect(1)
        .mount(&mock_server)
        .await;

    let err = client.send(&build_outbound_email_body()).await.unwrap_err();
    match err {
        ClientError::Timeout(d) => assert_eq!(d, timeout),
        other => panic!("expected ClientError::Timeout, got {other:?}"),
    }
}

#[tokio::test]
async fn send_batch_empty_returns_empty_without_http_call() {
    let mock_server = MockServer::start().await;
    let client = email_client(&mock_server.uri(), Duration::from_secs(2));

    Mock::given(any())
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&mock_server)
        .await;

    let responses = client.send_batch(&[]).await.expect("empty batch succeeds");
    assert!(responses.is_empty());
}

#[tokio::test]
async fn send_batch_rejects_over_max_batch_size_without_http_call() {
    let mock_server = MockServer::start().await;
    let client = email_client(&mock_server.uri(), Duration::from_secs(2));

    Mock::given(any())
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&mock_server)
        .await;

    let body = build_outbound_email_body();
    let bodies = vec![body; MAX_BATCH_SIZE + 1];
    let err = client.send_batch(&bodies).await.unwrap_err();
    assert!(matches!(err, ClientError::Configuration(_)));
}

#[tokio::test]
async fn send_batch_handles_success_and_partial_item_failures() {
    let mock_server = MockServer::start().await;
    let client = email_client(&mock_server.uri(), Duration::from_secs(2));

    let batch_response = json!([
        {
            "To": "ok@example.com",
            "SubmittedAt": "2026-06-06T12:00:00Z",
            "MessageID": "batch-msg-1",
            "ErrorCode": 0,
            "Message": "OK"
        },
        {
            "ErrorCode": 300,
            "Message": "Invalid 'From' address",
            "SubmittedAt": null
        }
    ]);

    Mock::given(header("X-Postmark-Server-Token", "test-server-token"))
        .and(header("Accept", "application/json"))
        .and(header("Content-Type", "application/json"))
        .and(path("/email/batch"))
        .and(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(batch_response))
        .expect(1)
        .mount(&mock_server)
        .await;

    let bodies = vec![build_outbound_email_body(), build_outbound_email_body()];
    let responses = client
        .send_batch(&bodies)
        .await
        .expect("partial batch failure should deserialize cleanly");

    assert_eq!(responses.len(), 2);
    assert!(responses[0].is_ok());
    assert_eq!(responses[0].message_id(), Some("batch-msg-1"));

    assert!(!responses[1].is_ok());
    assert_eq!(responses[1].error_code(), 300);
    assert_eq!(responses[1].message(), "Invalid 'From' address");
    assert_eq!(responses[1].message_id(), None);
    assert_eq!(responses[1].submitted_at(), None);
}

#[tokio::test]
async fn send_batch_returns_authentication_server_and_timeout_errors() {
    // 401
    {
        let mock_server = MockServer::start().await;
        let client = email_client(&mock_server.uri(), Duration::from_secs(2));
        Mock::given(path("/email/batch"))
            .respond_with(ResponseTemplate::new(401).set_body_string("unauthorized"))
            .expect(1)
            .mount(&mock_server)
            .await;

        let err = client
            .send_batch(&[build_outbound_email_body()])
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::Authentication(_)));
    }

    // 500
    {
        let mock_server = MockServer::start().await;
        let client = email_client(&mock_server.uri(), Duration::from_secs(2));
        Mock::given(path("/email/batch"))
            .respond_with(ResponseTemplate::new(500).set_body_string("boom"))
            .expect(1)
            .mount(&mock_server)
            .await;

        let err = client
            .send_batch(&[build_outbound_email_body()])
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            ClientError::ServerResponse {
                status_code: StatusCode::INTERNAL_SERVER_ERROR,
                ..
            }
        ));
    }

    // Timeout
    {
        let mock_server = MockServer::start().await;
        let timeout = Duration::from_millis(150);
        let client = email_client(&mock_server.uri(), timeout);
        Mock::given(path("/email/batch"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
            .expect(1)
            .mount(&mock_server)
            .await;

        let err = client
            .send_batch(&[build_outbound_email_body()])
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::Timeout(d) if d == timeout));
    }
}

struct FullEmailBodyMatcher;

impl wiremock::Match for FullEmailBodyMatcher {
    fn matches(&self, request: &Request) -> bool {
        let Ok(body): Result<serde_json::Value, _> = serde_json::from_slice(&request.body) else {
            return false;
        };

        body.get("From").and_then(|v| v.as_str()) == Some("sender@example.com")
            && body.get("To").and_then(|v| v.as_str()) == Some("to1@example.com, to2@example.com")
            && body.get("Cc").and_then(|v| v.as_str()) == Some("cc1@example.com, cc2@example.com")
            && body.get("Bcc").and_then(|v| v.as_str()) == Some("bcc@example.com")
            && body.get("ReplyTo").and_then(|v| v.as_str()) == Some("reply@example.com")
            && body.get("Subject").and_then(|v| v.as_str()) == Some("Greetings")
            && body.get("HtmlBody").and_then(|v| v.as_str()) == Some("<p>Hello</p>")
            && body.get("TextBody").and_then(|v| v.as_str()) == Some("Hello")
            && body.get("Tag").and_then(|v| v.as_str()) == Some("welcome")
            && body.get("Metadata").and_then(|m| m.get("env")).and_then(|v| v.as_str())
                == Some("staging")
            && body.get("TrackOpens").and_then(|v| v.as_bool()) == Some(false)
            && body.get("TrackLinks").and_then(|v| v.as_str()) == Some("HtmlOnly")
            && body
                .get("Attachments")
                .and_then(|a| a.as_array())
                .is_some_and(|arr| {
                    arr.len() == 1
                        && arr[0].get("Name").and_then(|v| v.as_str()) == Some("hello.txt")
                        && arr[0].get("Content").and_then(|v| v.as_str())
                            == Some("aGVsbG8gd29ybGQ=")
                        && arr[0].get("ContentType").and_then(|v| v.as_str()) == Some("text/plain")
                        && arr[0].get("ContentID").is_none()
                })
    }
}
