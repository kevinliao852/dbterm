use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;

fn request_suggestion(status: &'static str, body: &serde_json::Value) -> Result<Suggestion> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client {
        base_url: format!("http://{}/v1/", listener.local_addr().unwrap()),
        api_key: "local-key".into(),
        model: "test-model".into(),
    };
    let response = body.to_string();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(&stream);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
        }
        assert!(headers.starts_with("POST /v1/responses HTTP/1.1\r\n"));
        let headers = headers.to_ascii_lowercase();
        assert!(headers.contains("\r\nauthorization: bearer local-key\r\n"));
        let length = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .unwrap();
        let mut body = vec![0; length.parse().unwrap()];
        reader.read_exact(&mut body).unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["model"], "test-model");
        assert_eq!(
            body["input"][1]["content"],
            "SQL dialect: sqlite\n\nDatabase schema:\nCREATE TABLE users (id INTEGER);\n\nQuestion:\nHow many users?"
        );
        assert_eq!(body["text"]["format"]["strict"], true);
        assert_eq!(
            body["text"]["format"]["schema"]["required"],
            json!(["sql", "explanation"])
        );

        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n{response}",
            response.len()
        )
        .unwrap();
    });
    let result = client.generate(
        Engine::Sqlite,
        "CREATE TABLE users (id INTEGER);",
        "How many users?",
    );
    server.join().unwrap();
    result
}

#[test]
fn sends_schema_and_question_for_a_structured_suggestion() {
    let response = json!({
        "output": [
            {"type": "reasoning"},
            {"content": [{
                "type": "output_text",
                "text": r#"{"sql":" SELECT COUNT(*) FROM users ","explanation":"Counts users."}"#
            }]}
        ]
    });
    let suggestion = request_suggestion("200 OK", &response).unwrap();
    assert_eq!(suggestion.sql, "SELECT COUNT(*) FROM users");
    assert_eq!(suggestion.explanation, "Counts users.");
}

#[test]
fn reports_api_errors_without_echoing_the_key() {
    let response = json!({"error": {"message": "Expired token local-key"}});
    let error = request_suggestion("401 Unauthorized", &response)
        .unwrap_err()
        .to_string();
    assert!(error.contains("401"));
    assert!(error.contains("Expired token"));
    assert!(!error.contains("local-key"));
}

#[test]
fn rejects_missing_key_before_contacting_server() {
    let client = Client {
        api_key: String::new(),
        base_url: String::new(),
        model: String::new(),
    };
    let error = client
        .generate(Engine::Sqlite, "", "How many users?")
        .unwrap_err();
    assert!(error.to_string().contains("OPENAI_API_KEY"));
}

#[test]
fn accepts_single_read_queries() {
    for engine in Engine::ALL {
        for sql in [
            "SELECT * FROM users",
            "WITH active AS (SELECT * FROM users) SELECT * FROM active",
            "EXPLAIN SELECT * FROM users",
            "SELECT 'delete;', 42 AS answer;",
            "SELECT 1 UNION ALL SELECT 2",
        ] {
            validate(engine, sql).unwrap_or_else(|err| panic!("{engine:?} {sql}: {err}"));
        }
    }
}

#[test]
fn blocks_writes_and_unsafe_clauses() {
    for engine in Engine::ALL {
        for sql in [
            "",
            "INSERT INTO users VALUES (1)",
            "DROP TABLE users",
            "SELECT 1; DELETE FROM users",
            "SELECT 1; SELECT 2",
            "WITH removed AS (DELETE FROM users RETURNING *) SELECT * FROM removed",
            "EXPLAIN ANALYZE UPDATE users SET name = 'x'",
            "SELECT * INTO saved FROM users",
            "SELECT 1 UNION ALL SELECT * INTO copied FROM users",
            "SELECT * FROM users FOR UPDATE",
            "SELECT * FROM (SELECT * FROM users FOR SHARE) locked",
            "SELECT * FROM users LOCK IN SHARE MODE",
            "SELECT 1 INTO OUTFILE 'data.txt'",
            "SELECT 1 /*!50000 INTO OUTFILE 'data.txt' */",
            "SELECT 1 /*M! INTO OUTFILE 'data.txt' */",
        ] {
            assert!(validate(engine, sql).is_err(), "{engine:?} {sql}");
        }
    }
    assert!(validate(Engine::MySql, "SELECT @counter := 1").is_err());
}

#[test]
fn refuses_unusable_model_replies() {
    for content in [
        json!([]),
        json!([{"type":"refusal","refusal":"No data available."}]),
        json!([{"type":"output_text","text":"not structured"}]),
        json!([{"type":"output_text","text":r#"{"sql":" ","explanation":"Empty"}"#}]),
    ] {
        let response = json!({"output": [{"content": content}]});
        assert!(request_suggestion("200 OK", &response).is_err());
    }
}
