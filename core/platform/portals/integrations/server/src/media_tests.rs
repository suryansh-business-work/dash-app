//! Speech, pictures and transcripts: each provider's request and answer against a local stand-in, which connection
//! does the work, who may ask, and the tools of AI clients.

use crate::inbound_tests::harness;
use crate::media::{self, Piece, group, guess_ms, mp3_ms, vtt, work};
use crate::mock_tests::{Reply, Seen, conn, mock, ok, text};
use crate::ops_tests::{answered, please};
use crate::routes_tests::add;
use crate::store;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use mongodb::bson::doc;
use portal_engine::testing::Harness;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// A PNG of 3 by 2 pixels, as far as its header says.
fn png() -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend_from_slice(&3u32.to_be_bytes());
    b.extend_from_slice(&2u32.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0]);
    b
}

fn keyed(provider: &str) -> crate::store::Conn {
    conn(provider, json!({}), json!({ "api_key": "k-123456" }))
}

async fn run(
    provider: &str,
    replies: Vec<(&'static str, Reply)>,
    kind: &str,
    args: Value,
) -> (Result<Value, String>, Vec<Seen>) {
    let (ctx, seen) = mock(replies).await;
    let done = work(&ctx, &keyed(provider), kind, &args).await;
    let seen = seen.lock().unwrap().clone();
    (done, seen)
}

fn decoded(v: &Value) -> Vec<u8> {
    STANDARD
        .decode(v["file"]["data"].as_str().unwrap())
        .unwrap()
}

#[test]
fn an_mp3_says_how_long_it_plays() {
    let mut first = b"ID3\x04\0\0\0\0\0\0".to_vec();
    first.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
    first.resize(10 + 16_000, 0);
    assert_eq!(mp3_ms(&first), Some(1000));
    let mut second = vec![1, 2, 0xFF, 0xF3, 0x80, 0x00];
    second.resize(2 + 8000, 0);
    assert_eq!(mp3_ms(&second), Some(1000));
    assert_eq!(mp3_ms(&[0xFF, 0xFD, 0x90, 0x00]), None);
    assert_eq!(mp3_ms(&[0xFF, 0xFB, 0x00, 0x00]), None);
    assert_eq!(mp3_ms(&[0xFF, 0xEB, 0x90, 0x00]), None);
    assert_eq!(mp3_ms(b"no sound"), None);
    assert_eq!(guess_ms("one two three", 1.0), 1200);
    assert_eq!(guess_ms("one two three", 2.0), 600);
    assert_eq!(guess_ms("one", 0.0), 1600);
}

#[test]
fn transcripts_become_webvtt_and_words_become_pieces() {
    let pieces = vec![
        Piece {
            start: 0,
            end: 1500,
            text: "Hello --> there".into(),
            speaker: String::new(),
        },
        Piece {
            start: 3_723_004,
            end: 3_724_000,
            text: "Bye".into(),
            speaker: "<Asha>".into(),
        },
    ];
    assert_eq!(
        vtt(&pieces),
        "WEBVTT\n\n00:00:00.000 --> 00:00:01.500\nHello -> there\n\n01:02:03.004 --> 01:02:04.000\n<v Asha>Bye\n"
    );
    let w = |t: &str, start: f64, end: f64, kind: &str, who: &str| json!({ "text": t, "start": start, "end": end, "type": kind, "speaker_id": who });
    let words = vec![
        w("Hi", 0.0, 0.4, "word", "a"),
        w(" ", 0.4, 0.5, "spacing", "a"),
        w("all.", 0.5, 1.0, "word", "a"),
        w(" ", 1.0, 1.1, "spacing", "a"),
        w("(laughs)", 1.1, 1.5, "audio_event", "a"),
        w("Yes", 1.5, 2.0, "word", "b"),
        w(" ", 2.0, 2.1, "spacing", "b"),
        w(&"x".repeat(84), 2.1, 3.0, "word", "b"),
        w("Ok", 3.0, 3.5, "word", "a"),
        w(" ", 3.5, 3.6, "spacing", "a"),
    ];
    let got = group(&words);
    let short: Vec<(u64, u64, &str, &str)> = got
        .iter()
        .map(|p| {
            (
                p.start,
                p.end,
                &p.text[..p.text.len().min(3)],
                p.speaker.as_str(),
            )
        })
        .collect();
    assert_eq!(
        short,
        vec![
            (0, 1000, "Hi ", "a"),
            (1500, 2000, "Yes", "b"),
            (2100, 3000, "xxx", "b"),
            (3000, 3500, "Ok", "a"),
        ]
    );
    assert!(group(&[w(" ", 0.0, 1.0, "spacing", "")]).is_empty());
}

#[test]
fn only_some_providers_do_each_kind() {
    assert!(media::serves("openai", "image.generate"));
    assert!(!media::serves("elevenlabs", "image.generate"));
    assert!(media::serves("elevenlabs", "tts.speak"));
    assert!(!media::serves("deepgram", "tts.speak"));
    assert!(media::serves("deepgram", "stt.transcribe"));
    assert!(media::serves("sarvam", "tts.speak") && !media::serves("sarvam", "image.generate"));
    assert!(!media::serves("openai", "dns.records"));
    assert!(media::is_media("stt.transcribe") && !media::is_media("dns.save"));
    let e = media::file("big", "audio/mpeg", &vec![0; media::MAX_FILE + 1]).unwrap_err();
    assert!(e.contains("8 MB"), "{e}");
}

#[tokio::test]
async fn openai_reads_a_text_aloud() {
    let sound = text(200, "pretend mp3 bytes", "audio/mpeg");
    let args = json!({ "text": "Fresh bread every morning", "voice": "Nova", "language": "hi", "speed": 1.25 });
    let (v, seen) = run(
        "openai",
        vec![("/v1/audio/speech", sound.clone())],
        "tts.speak",
        args,
    )
    .await;
    let v = v.unwrap();
    assert_eq!(decoded(&v), b"pretend mp3 bytes");
    assert_eq!(
        (&v["file"]["mime"], &v["file"]["name"], &v["file"]["size"]),
        (&json!("audio/mpeg"), &json!("speech.mp3"), &json!(17))
    );
    assert_eq!(
        (&v["voice"], &v["model"], &v["ms"]),
        (&json!("nova"), &json!("gpt-4o-mini-tts"), &json!(1280))
    );
    assert_eq!(seen[0].auth, "Bearer k-123456");
    assert_eq!(
        seen[0].json(),
        json!({ "model": "gpt-4o-mini-tts", "input": "Fresh bread every morning", "voice": "nova",
            "response_format": "mp3", "speed": 1.25, "instructions": "Speak in the language hi." })
    );

    // The older models take no instructions; an organization id goes along.
    let (ctx, seen) = mock(vec![("/v1/audio/speech", sound)]).await;
    let c = conn(
        "openai",
        json!({ "organization": "org-9" }),
        json!({ "api_key": "k-123456" }),
    );
    let args = json!({ "text": "Hi", "model": "tts-1", "language": "en" });
    work(&ctx, &c, "tts.speak", &args).await.unwrap();
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0].header("openai-organization"), "org-9");
    assert_eq!(seen[0].json()["voice"], "alloy");
    assert!(seen[0].json().get("instructions").is_none());

    for (args, why) in [
        (json!({ "text": " " }), "Write what the voice says"),
        (json!({ "text": "x".repeat(4097) }), "At most 4096"),
        (json!({ "text": "Hi", "speed": 5 }), "between 0.25 and 4"),
        (
            json!({ "text": "Hi", "voice": "robot" }),
            "no voice called robot",
        ),
        (
            json!({ "text": "Hi", "language": "en_GB!" }),
            "like en or hi",
        ),
        (
            json!({ "text": "Hi", "model": "a b" }),
            "characters no model has",
        ),
    ] {
        let (v, seen) = run("openai", vec![], "tts.speak", args).await;
        let e = v.unwrap_err();
        assert!(e.contains(why), "{e}");
        assert!(seen.is_empty());
    }
    let (v, _) = run(
        "openai",
        vec![(
            "/v1/audio/speech",
            (
                400,
                json!({ "error": { "message": "Input too long" } }),
                vec![],
            ),
        )],
        "tts.speak",
        json!({ "text": "Hi" }),
    )
    .await;
    assert_eq!(v.unwrap_err(), "OpenAI answered 400 Input too long");
    let (v, _) = run(
        "openai",
        vec![("/v1/audio/speech", text(200, "", "audio/mpeg"))],
        "tts.speak",
        json!({ "text": "Hi" }),
    )
    .await;
    assert_eq!(v.unwrap_err(), "OpenAI gave back nothing.");
    let (v, _) = run("openai", vec![], "tts.speak", json!({ "text": "Hi" })).await;
    assert!(v.unwrap_err().contains("404"));
}

#[tokio::test]
async fn elevenlabs_reads_a_text_aloud() {
    let path = "/v1/text-to-speech/21m00Tcm4TlvDq8Ry4Ws";
    let (v, seen) = run(
        "elevenlabs",
        vec![(path, text(200, "voice", "audio/mpeg"))],
        "tts.speak",
        json!({ "text": "Hello there", "language": "en", "speed": 3 }),
    )
    .await;
    let v = v.unwrap();
    assert_eq!(decoded(&v), b"voice");
    assert_eq!(v["model"], "eleven_multilingual_v2");
    assert_eq!(seen[0].header("xi-api-key"), "k-123456");
    assert_eq!(seen[0].query, "output_format=mp3_44100_128");
    assert_eq!(
        seen[0].json(),
        json!({ "text": "Hello there", "model_id": "eleven_multilingual_v2", "language_code": "en",
            "voice_settings": { "speed": 1.2 } })
    );
    let (v, seen) = run(
        "elevenlabs",
        vec![],
        "tts.speak",
        json!({ "text": "Hi", "voice": "../x" }),
    )
    .await;
    assert!(v.unwrap_err().contains("id of an ElevenLabs voice"));
    assert!(seen.is_empty());
    let (v, seen) = run(
        "elevenlabs",
        vec![("/v1/text-to-speech/v2", text(200, "ok", "audio/mpeg"))],
        "tts.speak",
        json!({ "text": "Hi", "voice": "v2" }),
    )
    .await;
    assert!(v.is_ok());
    assert!(seen[0].json().get("language_code").is_none());
}

#[tokio::test]
async fn sarvam_speaks_the_languages_of_india() {
    let said = |v: &[u8]| ok(json!({ "audios": [STANDARD.encode(v)] }));
    let (v, seen) = run(
        "sarvam",
        vec![("/text-to-speech", said(b"voice"))],
        "tts.speak",
        json!({ "text": "नमस्ते", "speed": 3 }),
    )
    .await;
    let v = v.unwrap();
    assert_eq!(decoded(&v), b"voice");
    assert_eq!(seen[0].header("api-subscription-key"), "k-123456");
    assert_eq!(
        seen[0].json(),
        json!({ "text": "नमस्ते", "language_code": "hi-IN", "model": "bulbul:v3", "speaker": "shubh",
            "output_audio_codec": "mp3", "pace": 2.0 })
    );
    let named = json!({ "text": "Hello", "language": "or", "voice": "Priya" });
    let replies = vec![("/text-to-speech", said(b"v"))];
    let (v, seen) = run("sarvam", replies, "tts.speak", named).await;
    assert_eq!(v.unwrap()["voice"], "priya");
    assert_eq!(seen[0].json()["language_code"], "od-IN");
    for (args, reply, why) in [
        (json!({ "text": "Hi" }), said(b""), "gave back nothing"),
        (
            json!({ "text": "Hallo", "language": "de" }),
            said(b"v"),
            "languages of India",
        ),
        (json!({ "text": "a".repeat(2501) }), said(b"v"), "2500"),
    ] {
        let (v, _) = run(
            "sarvam",
            vec![("/text-to-speech", reply)],
            "tts.speak",
            args,
        )
        .await;
        let e = v.unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

#[tokio::test]
async fn openai_makes_a_picture() {
    let made =
        json!({ "data": [{ "b64_json": STANDARD.encode(png()), "revised_prompt": "A loaf" }] });
    let (v, seen) = run(
        "openai",
        vec![("/v1/images/generations", ok(made.clone()))],
        "image.generate",
        json!({ "prompt": "Bread on a table", "size": "1024x1536", "quality": "high" }),
    )
    .await;
    let v = v.unwrap();
    assert_eq!(decoded(&v), png());
    assert_eq!(
        (
            &v["file"]["name"],
            &v["file"]["mime"],
            &v["width"],
            &v["height"]
        ),
        (
            &json!("picture.png"),
            &json!("image/png"),
            &json!(3),
            &json!(2)
        )
    );
    assert_eq!(v["revisedPrompt"], "A loaf");
    assert_eq!(
        seen[0].json(),
        json!({ "model": "gpt-image-1", "prompt": "Bread on a table", "n": 1, "size": "1024x1536",
            "output_format": "jpeg", "output_compression": 85, "quality": "high" })
    );

    // DALL-E has sizes of its own and is asked for the bytes.
    for (model, size, sent) in [
        ("dall-e-3", "1024x1536", "1024x1792"),
        ("dall-e-3", "1536x1024", "1792x1024"),
        ("dall-e-2", "1536x1024", "1024x1024"),
    ] {
        let (v, seen) = run(
            "openai",
            vec![("/v1/images/generations", ok(made.clone()))],
            "image.generate",
            json!({ "prompt": "Bread", "size": size, "model": model, "quality": "ultra" }),
        )
        .await;
        assert!(v.is_ok());
        let body = seen[0].json();
        assert_eq!(
            (&body["size"], &body["response_format"]),
            (&json!(sent), &json!("b64_json"))
        );
        assert!(body.get("quality").is_none());
    }
    for (bytes, ext) in [
        (b"\xFF\xD8\xFFjpeg".to_vec(), "jpg"),
        (b"RIFF\0\0\0\0WEBPVP8 ".to_vec(), "webp"),
        (b"GIF89a\x01\0\x01\0".to_vec(), "gif"),
    ] {
        let got = json!({ "data": [{ "b64_json": STANDARD.encode(bytes) }] });
        let (v, _) = run(
            "openai",
            vec![("/v1/images/generations", ok(got))],
            "image.generate",
            json!({ "prompt": "Bread" }),
        )
        .await;
        assert_eq!(v.unwrap()["file"]["name"], format!("picture.{ext}"));
    }

    for (args, reply, why) in [
        (json!({ "prompt": "" }), None, "Say what the picture shows"),
        (json!({ "prompt": "x".repeat(4001) }), None, "at most 4000"),
        (
            json!({ "prompt": "Bread", "size": "10x10" }),
            None,
            "The size is",
        ),
        (
            json!({ "prompt": "Bread" }),
            Some(json!({ "data": [] })),
            "gave back no picture",
        ),
        (
            json!({ "prompt": "Bread" }),
            Some(json!({ "data": [{ "b64_json": "%%%" }] })),
            "could not be read",
        ),
        (
            json!({ "prompt": "Bread" }),
            Some(json!({ "data": [{ "b64_json": STANDARD.encode(b"%PDF-1") }] })),
            "not a picture",
        ),
    ] {
        let replies = reply
            .map(|r| vec![("/v1/images/generations", ok(r))])
            .unwrap_or_default();
        let (v, _) = run("openai", replies, "image.generate", args).await;
        let e = v.unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    let (v, seen) = run(
        "elevenlabs",
        vec![],
        "image.generate",
        json!({ "prompt": "Bread" }),
    )
    .await;
    assert_eq!(v.unwrap_err(), "ElevenLabs cannot make a picture.");
    assert!(seen.is_empty());
}

#[tokio::test]
async fn openai_writes_down_a_recording_it_reads_itself() {
    let heard = json!({ "text": " Hello. Bye. ", "language": "english", "duration": 3.5,
        "segments": [{ "start": 0.0, "end": 1.2, "text": " Hello." }, { "start": 1.2, "end": 3.5, "text": " Bye." },
            { "start": 3.5, "end": 3.5, "text": " " }] });
    let recording = (
        200,
        json!("RIFFsound"),
        vec![
            ("content-type", "audio/wav"),
            ("content-disposition", "attachment; filename=\"call.wav\""),
        ],
    );
    let (v, seen) = run(
        "openai",
        vec![
            ("/rec/call.wav", recording),
            ("/v1/audio/transcriptions", ok(heard)),
        ],
        "stt.transcribe",
        json!({ "url": "https://files.example/rec/call.wav", "language": "en", "prompt": "Bakery names" }),
    )
    .await;
    let v = v.unwrap();
    assert_eq!(
        (&v["text"], &v["language"], &v["seconds"], &v["model"]),
        (
            &json!("Hello. Bye."),
            &json!("english"),
            &json!(3.5),
            &json!("whisper-1")
        )
    );
    assert_eq!(
        v["segments"],
        json!([{ "start": 0, "end": 1200, "text": "Hello." }, { "start": 1200, "end": 3500, "text": "Bye." }])
    );
    assert!(
        v["vtt"]
            .as_str()
            .unwrap()
            .contains("00:00:01.200 --> 00:00:03.500\nBye.")
    );
    let sent = &seen[1];
    for part in [
        "name=\"model\"\r\n\r\nwhisper-1",
        "name=\"response_format\"\r\n\r\nverbose_json",
        "name=\"timestamp_granularities[]\"\r\n\r\nsegment",
        "name=\"language\"\r\n\r\nen",
        "name=\"prompt\"\r\n\r\nBakery names",
        "filename=\"call.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFsound",
    ] {
        assert!(sent.body.contains(part), "{part}: {}", sent.body);
    }
    for (args, why) in [
        (
            json!({ "url": "http://files.example/a.mp3" }),
            "https address of the recording",
        ),
        (
            json!({ "url": "https://files.example/a.mp3", "language": "e n" }),
            "like en or hi",
        ),
        (
            json!({ "url": "https://files.example/gone.mp3" }),
            "answered 404",
        ),
    ] {
        let (v, _) = run("openai", vec![], "stt.transcribe", args).await;
        let e = v.unwrap_err();
        assert!(e.contains(why), "{e}");
    }
    // Without a language the provider finds it out, and says nothing of it when it does not.
    let (v, seen) = run(
        "openai",
        vec![
            ("/a.mp3", text(200, "ID3", "audio/mpeg")),
            ("/v1/audio/transcriptions", ok(json!({ "text": "Hi" }))),
        ],
        "stt.transcribe",
        json!({ "url": "https://files.example/a.mp3" }),
    )
    .await;
    let v = v.unwrap();
    assert_eq!((&v["language"], &v["segments"]), (&json!(""), &json!([])));
    assert!(!seen[1].body.contains("name=\"language\""));
}

#[tokio::test]
async fn deepgram_and_elevenlabs_fetch_the_recording_themselves() {
    let heard = json!({ "metadata": { "duration": 4.0 }, "results": {
        "channels": [{ "detected_language": "hi", "alternatives": [{ "transcript": "Namaste. Ji." }] }],
        "utterances": [{ "start": 0.1, "end": 1.0, "transcript": "Namaste.", "speaker": 0 },
            { "start": 1.0, "end": 2.0, "transcript": "Ji." }, { "start": 2.0, "end": 2.0, "transcript": "" }] } });
    let link = "https://files.example/a.mp3";
    let (v, seen) = run(
        "deepgram",
        vec![("/v1/listen", ok(heard.clone()))],
        "stt.transcribe",
        json!({ "url": link }),
    )
    .await;
    let v = v.unwrap();
    assert_eq!(
        (&v["text"], &v["language"], &v["seconds"], &v["model"]),
        (
            &json!("Namaste. Ji."),
            &json!("hi"),
            &json!(4.0),
            &json!("nova-3")
        )
    );
    assert_eq!(
        v["segments"],
        json!([{ "start": 100, "end": 1000, "text": "Namaste.", "speaker": "Speaker 1" },
            { "start": 1000, "end": 2000, "text": "Ji." }])
    );
    assert!(v["vtt"].as_str().unwrap().contains("<v Speaker 1>Namaste."));
    assert_eq!(seen[0].auth, "Token k-123456");
    assert_eq!(seen[0].json(), json!({ "url": link }));
    assert!(
        seen[0].query.contains("utterances=true") && seen[0].query.contains("detect_language=true")
    );
    let mut said = heard;
    said["results"]["channels"][0]
        .as_object_mut()
        .unwrap()
        .remove("detected_language");
    let (v, seen) = run(
        "deepgram",
        vec![("/v1/listen", ok(said))],
        "stt.transcribe",
        json!({ "url": link, "language": "en" }),
    )
    .await;
    assert_eq!(v.unwrap()["language"], "en");
    assert!(seen[0].query.contains("language=en"));

    let words = json!({ "text": "Hi all.", "language_code": "eng", "words": [
        { "text": "Hi", "start": 0.0, "end": 0.3, "type": "word", "speaker_id": "speaker_0" },
        { "text": " ", "start": 0.3, "end": 0.4, "type": "spacing", "speaker_id": "speaker_0" },
        { "text": "all.", "start": 0.4, "end": 0.9, "type": "word", "speaker_id": "speaker_0" }] });
    let (v, seen) = run(
        "elevenlabs",
        vec![("/v1/speech-to-text", ok(words))],
        "stt.transcribe",
        json!({ "url": link, "language": "en" }),
    )
    .await;
    let v = v.unwrap();
    assert_eq!(
        (&v["text"], &v["language"], &v["seconds"], &v["model"]),
        (
            &json!("Hi all."),
            &json!("eng"),
            &json!(0.9),
            &json!("scribe_v1")
        )
    );
    assert_eq!(
        v["segments"],
        json!([{ "start": 0, "end": 900, "text": "Hi all.", "speaker": "speaker_0" }])
    );
    for part in [
        "name=\"cloud_storage_url\"\r\n\r\nhttps://files.example/a.mp3",
        "name=\"diarize\"\r\n\r\ntrue",
        "name=\"language_code\"\r\n\r\nen",
    ] {
        assert!(seen[0].body.contains(part), "{part}");
    }
    let (v, seen) = run(
        "elevenlabs",
        vec![("/v1/speech-to-text", ok(json!({ "text": "" })))],
        "stt.transcribe",
        json!({ "url": link }),
    )
    .await;
    assert_eq!(v.unwrap()["language"], "");
    assert!(!seen[0].body.contains("language_code"));
}

/* ------------------------------ through events ------------------------------ */

async fn connected(h: &Harness, provider: &str, name: &str, values: Value) -> String {
    let id = add(h, provider, name, values).await;
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &id },
            doc! { "$set": { "status": "connected" } },
        )
        .await
        .unwrap();
    id
}

async fn asked(h: &Harness, portal: &str, id: &str, kind: &str, args: Value, conn: &str) -> Value {
    h.send(please(portal, id, "demo", kind, &args, conn)).await;
    answered(h, portal, "demo", id).await
}

#[tokio::test]
async fn portals_ask_for_speech_pictures_and_transcripts_through_the_right_connection() {
    let (ctx, seen) = mock(vec![
        ("/v1/audio/speech", text(200, "mp3", "audio/mpeg")),
        (
            "/v1/text-to-speech/21m00Tcm4TlvDq8Ry4Ws",
            text(200, "eleven", "audio/mpeg"),
        ),
        ("/v1/listen", ok(json!({ "results": { "utterances": [] } }))),
    ])
    .await;
    let seen: Arc<Mutex<Vec<Seen>>> = seen;
    let h = harness(ctx).await;

    // Nothing connected yet.
    let v = asked(
        &h,
        "marketing",
        "r1",
        "tts.speak",
        json!({ "text": "Hi" }),
        "",
    )
    .await;
    assert_eq!(v["status"], "failed");
    assert_eq!(
        v["error"],
        "No connection makes a speech: add OpenAI, ElevenLabs or Sarvam in Integrations."
    );
    let v = asked(
        &h,
        "marketing",
        "r2",
        "image.generate",
        json!({ "prompt": "x" }),
        "",
    )
    .await;
    assert_eq!(
        v["error"],
        "No connection makes a picture: add OpenAI in Integrations."
    );

    // An AI connection of another provider does not count; one that does not work is said so.
    add(&h, "anthropic", "Claude", json!({ "api_key": "sk-ant" })).await;
    let open = add(&h, "openai", "GPT", json!({ "api_key": "sk-open-123" })).await;
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &open },
            doc! { "$set": { "status": "error", "statusMessage": "the key was refused" } },
        )
        .await
        .unwrap();
    let v = asked(
        &h,
        "marketing",
        "r3",
        "tts.speak",
        json!({ "text": "Hi" }),
        "",
    )
    .await;
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("speech connection \"GPT\" is not working"),
        "{v}"
    );
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &open },
            doc! { "$set": { "status": "connected" } },
        )
        .await
        .unwrap();
    let v = asked(
        &h,
        "marketing",
        "r4",
        "tts.speak",
        json!({ "text": "Hi" }),
        "",
    )
    .await;
    assert_eq!(v["status"], "completed", "{v}");
    assert_eq!(
        STANDARD
            .decode(v["data"]["file"]["data"].as_str().unwrap())
            .unwrap(),
        b"mp3"
    );
    assert_eq!(v["data"]["provider"], "OpenAI");

    // A connection kept for Marketing comes first.
    let eleven = connected(
        &h,
        "elevenlabs",
        "Voices",
        json!({ "api_key": "xi-123456" }),
    )
    .await;
    store::coll(&h.records.db)
        .update_one(
            doc! { "_id": &eleven },
            doc! { "$set": { "portals": ["marketing"] } },
        )
        .await
        .unwrap();
    let v = asked(
        &h,
        "marketing",
        "r5",
        "tts.speak",
        json!({ "text": "Hi" }),
        "",
    )
    .await;
    assert_eq!(v["data"]["provider"], "ElevenLabs", "{v}");
    // One named is used, when it can do the work.
    let v = asked(
        &h,
        "marketing",
        "r6",
        "tts.speak",
        json!({ "text": "Hi" }),
        &open,
    )
    .await;
    assert_eq!(v["data"]["provider"], "OpenAI", "{v}");
    let gram = connected(&h, "deepgram", "Listen", json!({ "api_key": "dg-123456" })).await;
    let v = asked(
        &h,
        "marketing",
        "r7",
        "tts.speak",
        json!({ "text": "Hi" }),
        &gram,
    )
    .await;
    assert_eq!(v["error"], "This connection cannot make a speech.");

    // Transcripts for Website, Tech, Support and Admin; nothing else for them, and no transcripts for Marketing.
    let link = json!({ "url": "https://files.example/a.mp3" });
    let v = asked(&h, "website", "r8", "stt.transcribe", link.clone(), &gram).await;
    assert_eq!(v["status"], "completed", "{v}");
    assert_eq!(v["data"]["provider"], "Deepgram");
    for (portal, kind) in [
        ("website", "tts.speak"),
        ("tech", "image.generate"),
        ("marketing", "stt.transcribe"),
        ("crm", "tts.speak"),
    ] {
        let v = asked(
            &h,
            portal,
            &format!("x-{portal}-{kind}"),
            kind,
            json!({}),
            "",
        )
        .await;
        assert_eq!(
            v["error"],
            format!("{portal} may not ask for this kind of work."),
            "{kind}"
        );
    }
    for portal in ["tech", "support", "admin"] {
        let v = asked(
            &h,
            portal,
            &format!("s-{portal}"),
            "stt.transcribe",
            link.clone(),
            &gram,
        )
        .await;
        assert_eq!(v["status"], "completed", "{portal}: {v}");
    }
    // The run route of a connection does the same for the people who manage it.
    let (s, v) = h
        .post(
            &format!("/api/o/demo/connections/{gram}/run"),
            json!({ "kind": "image.generate", "args": { "prompt": "x" } }),
        )
        .await;
    assert_eq!(s, axum::http::StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(
        v["message"]
            .as_str()
            .or(v["error"].as_str())
            .unwrap_or_default(),
        "This connection cannot do that kind of work."
    );
    // Keys never went anywhere but to their provider.
    let leaked = seen
        .lock()
        .unwrap()
        .iter()
        .any(|s| s.body.contains("sk-open-123"));
    assert!(!leaked);
    h.drop().await;
}

#[tokio::test]
async fn ai_clients_get_the_files_made_for_them_kept_for_a_day() {
    let made = json!({ "data": [{ "b64_json": STANDARD.encode(png()) }] });
    let (ctx, _) = mock(vec![
        ("/v1/audio/speech", text(200, "mp3", "audio/mpeg")),
        ("/v1/images/generations", ok(made)),
        (
            "/v1/listen",
            ok(json!({ "results": { "utterances": [{ "start": 0, "end": 1, "transcript": "Hi" }] } })),
        ),
    ])
    .await;
    let h = harness(ctx).await;
    let mut mcp = h.mcp().await;
    let why = "Make a sample.";
    let e = mcp
        .call(
            "generate_image",
            json!({ "org": "demo", "prompt": "Bread", "reason": why }),
        )
        .await
        .unwrap_err();
    assert!(e.contains("add OpenAI in Integrations"), "{e}");
    connected(&h, "openai", "GPT", json!({ "api_key": "sk-open-123" })).await;
    let gram = connected(&h, "deepgram", "Listen", json!({ "api_key": "dg-123456" })).await;
    let v = mcp
        .call(
            "speak_text",
            json!({ "org": "demo", "text": "Hi", "voice": "echo", "reason": why }),
        )
        .await
        .unwrap();
    let id = v["file"]["id"].as_str().unwrap().to_owned();
    assert_eq!(v["file"]["url"], format!("/api/o/demo/files/{id}"));
    assert!(v["file"].get("data").is_none());
    let (_, bytes) = portal_engine::files::bytes(&h.records.db, "demo", &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(bytes, b"mp3");
    let v = mcp
        .call(
            "generate_image",
            json!({ "org": "demo", "prompt": "Bread", "size": "auto", "reason": why }),
        )
        .await
        .unwrap();
    assert_eq!(v["file"]["mime"], "image/png");
    let v = mcp
        .call(
            "transcribe_recording_timed",
            json!({ "org": "demo", "url": "https://files.example/a.mp3", "connection": gram, "reason": why }),
        )
        .await
        .unwrap();
    assert_eq!(v["segments"][0]["text"], "Hi", "{v}");
    assert!(v.get("file").is_none());
    h.drop().await;
}

#[tokio::test]
async fn the_chosen_connection_and_model_do_the_work() {
    let (ctx, seen) = mock(vec![("/v1/audio/speech", text(200, "mp3", "audio/mpeg"))]).await;
    let h = harness(ctx).await;
    let first = connected(&h, "openai", "First", json!({ "api_key": "sk-first1" })).await;
    let second = connected(&h, "openai", "Second", json!({ "api_key": "sk-second" })).await;
    let speech = doc! { "connection": &second, "model": "tts-9" };
    let choice = doc! { "_id": "demo", "tasks": { "speech": speech } };
    let kept = h.records.db.collection("_ai_defaults");
    kept.insert_one(choice).await.unwrap();
    for (n, args, through, key, model) in [
        ("d1", json!({ "text": "Hi" }), "", "sk-second", "tts-9"),
        (
            "d2",
            json!({ "text": "Hi", "model": "tts-1" }),
            "",
            "sk-second",
            "tts-1",
        ),
        (
            "d3",
            json!({ "text": "Hi" }),
            first.as_str(),
            "sk-first1",
            "gpt-4o-mini-tts",
        ),
    ] {
        let v = asked(&h, "marketing", n, "tts.speak", args, through).await;
        assert_eq!(v["status"], "completed", "{v}");
        let seen = seen.lock().unwrap();
        let last = seen.last().unwrap();
        assert_eq!(last.header("authorization"), format!("Bearer {key}"));
        assert_eq!(last.json()["model"], model);
    }
    h.drop().await;
}
