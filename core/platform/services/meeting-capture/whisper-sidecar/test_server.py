"""Tests of the sidecar with a fake model (no model library, no download): `python -m unittest` in this folder."""

import http.client
import json
import threading
import unittest
import urllib.error
import urllib.request
from types import SimpleNamespace

import server

BOUNDARY = "----test-boundary"


def form(fields, audio=b"RIFF\r\n\r\n--not-a-delimiter\x00\xff"):
    """A multipart body the way OpenAI clients (and the capture worker) write it."""
    parts = []
    for name, value in fields.items():
        parts.append(f'--{BOUNDARY}\r\nContent-Disposition: form-data; name="{name}"\r\n\r\n{value}\r\n'.encode())
    parts.append(
        f'--{BOUNDARY}\r\nContent-Disposition: form-data; name="file"; filename="part.wav"\r\n'
        "Content-Type: audio/wav\r\n\r\n".encode() + audio + b"\r\n"
    )
    parts.append(f"--{BOUNDARY}--\r\n".encode())
    return b"".join(parts)


class FakeModel:
    def __init__(self):
        self.calls = []

    def transcribe(self, audio, **options):
        self.calls.append((audio.read(), options))
        found = [
            SimpleNamespace(start=0.0, end=1.234, text=" Hello there. ", avg_logprob=-0.2, no_speech_prob=0.01),
            SimpleNamespace(start=1.5, end=2.0, text="Bye.", avg_logprob=-0.4, no_speech_prob=0.02),
        ]
        return iter(found), SimpleNamespace(language="en", duration=2.0)


def env(**over):
    base = {"PORT": "8000", "WHISPER_MODEL": "tiny", "WHISPER_PRELOAD": "0"}
    base.update(over)
    return server.Settings(base)


class Parsing(unittest.TestCase):
    def test_reads_fields_and_the_file_even_when_it_holds_the_delimiter_text(self):
        audio = b"\x00\x01--" + BOUNDARY.encode() + b"-almost\r\n\r\n\xff"
        fields = server.parse_multipart(f"multipart/form-data; boundary={BOUNDARY}", form({"model": "whisper", "language": "hi"}, audio))
        self.assertEqual(fields["model"], (None, b"whisper"))
        self.assertEqual(fields["language"], (None, b"hi"))
        self.assertEqual(fields["file"], ("part.wav", audio))

    def test_reads_a_quoted_boundary(self):
        fields = server.parse_multipart(f'multipart/form-data; boundary="{BOUNDARY}"', form({"a": "1"}))
        self.assertEqual(fields["a"][1], b"1")

    def test_refuses_what_is_not_a_form(self):
        for kind in ("application/json", "multipart/form-data", ""):
            with self.assertRaises(server.HttpError) as caught:
                server.parse_multipart(kind, b"{}")
            self.assertEqual(caught.exception.status, 400)

    def test_skips_parts_without_a_name_or_a_body(self):
        body = f'--{BOUNDARY}\r\nContent-Type: text/plain\r\n\r\nx\r\n--{BOUNDARY}\r\nbroken\r\n--{BOUNDARY}--\r\n'.encode()
        self.assertEqual(server.parse_multipart(f"multipart/form-data; boundary={BOUNDARY}", body), {})


class Settings(unittest.TestCase):
    def test_defaults_work_on_a_plain_cpu(self):
        s = server.Settings({})
        self.assertEqual((s.model, s.device, s.compute_type, s.port, s.vad, s.concurrency), ("small", "auto", "int8", 8000, True, 1))

    def test_reads_the_environment_and_refuses_what_is_out_of_range(self):
        s = server.Settings({"WHISPER_MODEL": "large-v3", "WHISPER_VAD": "0", "WHISPER_CONCURRENCY": "2", "WHISPER_API_KEY": "k"})
        self.assertEqual((s.model, s.vad, s.concurrency, s.api_key), ("large-v3", False, 2, "k"))
        with self.assertRaises(SystemExit):
            server.Settings({"PORT": "0"})
        with self.assertRaises(SystemExit):
            server.Settings({"PORT": "many"})


class Rendering(unittest.TestCase):
    segments = [{"id": 0, "start": 0.0, "end": 1.0, "text": "Hello"}, {"id": 1, "start": 1.0, "end": 2.0, "text": ""}, {"id": 2, "start": 2.0, "end": 3.0, "text": "world"}]

    def test_formats(self):
        kind, body = server.render("json", "en", 3.0, self.segments)
        self.assertEqual((kind, json.loads(body)), ("application/json", {"text": "Hello world"}))
        kind, body = server.render("text", "en", 3.0, self.segments)
        self.assertEqual((kind, body), ("text/plain; charset=utf-8", "Hello world\n"))
        kind, body = server.render("verbose_json", "hi", 3.0, self.segments)
        answer = json.loads(body)
        self.assertEqual((answer["language"], answer["duration"], answer["text"], len(answer["segments"])), ("hi", 3.0, "Hello world", 3))

    def test_the_key_is_checked_without_leaking_its_length(self):
        self.assertTrue(server.allowed("", ""))
        self.assertTrue(server.allowed("Bearer secret", "secret"))
        self.assertFalse(server.allowed("Bearer wrong", "secret"))
        self.assertFalse(server.allowed("", "secret"))
        self.assertFalse(server.allowed("secret", "secret"))


class Running(unittest.TestCase):
    def setUp(self):
        self.model = FakeModel()
        self.settings = env(WHISPER_MAX_UPLOAD_MB="1")
        self.transcriber = server.Transcriber(self.settings, lambda _settings: self.model)
        self.server = self._start()
        self.base = f"http://127.0.0.1:{self.server.server_address[1]}"

    def _start(self):
        httpd = server.ThreadingHTTPServer(("127.0.0.1", 0), server.handler_for(self.transcriber))
        httpd.daemon_threads = True
        threading.Thread(target=httpd.serve_forever, daemon=True).start()
        return httpd

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()

    def post(self, body, kind=f"multipart/form-data; boundary={BOUNDARY}", headers=None):
        request = urllib.request.Request(self.base + "/v1/audio/transcriptions", data=body, method="POST")
        request.add_header("Content-Type", kind)
        for name, value in (headers or {}).items():
            request.add_header(name, value)
        try:
            with urllib.request.urlopen(request) as answer:
                return answer.status, answer.read().decode()
        except urllib.error.HTTPError as error:
            return error.code, error.read().decode()

    def test_health_says_whether_the_model_is_loaded(self):
        with urllib.request.urlopen(self.base + "/health") as answer:
            self.assertEqual(json.loads(answer.read()), {"ok": True, "ready": False, "model": "tiny"})
        self.post(form({"response_format": "json"}))
        with urllib.request.urlopen(self.base + "/health") as answer:
            self.assertTrue(json.loads(answer.read())["ready"])

    def test_turns_a_part_into_segments_the_way_the_worker_reads_them(self):
        status, body = self.post(form({"model": "whisper", "response_format": "verbose_json", "language": "hi", "prompt": "Asha", "temperature": "0"}))
        self.assertEqual(status, 200)
        answer = json.loads(body)
        self.assertEqual(answer["language"], "hi")
        self.assertEqual([(s["start"], s["end"], s["text"]) for s in answer["segments"]], [(0.0, 1.23, "Hello there."), (1.5, 2.0, "Bye.")])
        audio, options = self.model.calls[0]
        self.assertTrue(audio.startswith(b"RIFF"))
        self.assertEqual((options["language"], options["initial_prompt"], options["temperature"], options["vad_filter"]), ("hi", "Asha", 0.0, True))

    def test_detects_the_language_when_none_is_given(self):
        status, body = self.post(form({"response_format": "verbose_json"}))
        self.assertEqual((status, json.loads(body)["language"]), (200, "en"))
        self.assertIsNone(self.model.calls[0][1]["language"])
        self.assertIsNone(self.model.calls[0][1]["initial_prompt"])

    def test_says_what_is_wrong_with_a_request(self):
        self.assertEqual(self.post(b"{}", "application/json")[0], 400)
        self.assertEqual(self.post(form({"response_format": "srt"}))[0], 400)
        self.assertEqual(self.post(form({"temperature": "hot"}))[0], 400)
        self.assertEqual(self.post(f"--{BOUNDARY}--\r\n".encode())[0], 400)
        self.assertEqual(self.post(b"")[0], 400)
        connection = http.client.HTTPConnection("127.0.0.1", self.server.server_address[1])
        connection.putrequest("POST", "/v1/audio/transcriptions")
        connection.putheader("Content-Type", f"multipart/form-data; boundary={BOUNDARY}")
        connection.putheader("Content-Length", str(2 * 1024 * 1024))
        connection.endheaders()
        self.assertEqual(connection.getresponse().status, 413)
        connection.close()

    def test_a_failing_model_is_a_500_that_says_nothing_about_why(self):
        self.model.transcribe = lambda *a, **k: (_ for _ in ()).throw(RuntimeError("secret path /models/x"))
        status, body = self.post(form({}))
        self.assertEqual(status, 500)
        self.assertNotIn("secret", body)

    def test_a_key_is_needed_when_one_is_set(self):
        self.transcriber.settings.api_key = "k"
        self.assertEqual(self.post(form({}))[0], 401)
        self.assertEqual(self.post(form({}), headers={"Authorization": "Bearer k"})[0], 200)

    def test_unknown_paths(self):
        with self.assertRaises(urllib.error.HTTPError) as caught:
            urllib.request.urlopen(self.base + "/nothing")
        self.assertEqual(caught.exception.code, 404)
        request = urllib.request.Request(self.base + "/other", data=b"x", method="POST")
        with self.assertRaises(urllib.error.HTTPError) as caught:
            urllib.request.urlopen(request)
        self.assertEqual(caught.exception.code, 404)
        with urllib.request.urlopen(self.base + "/v1/models") as answer:
            self.assertEqual(json.loads(answer.read())["data"][0]["id"], "tiny")


if __name__ == "__main__":
    unittest.main()
