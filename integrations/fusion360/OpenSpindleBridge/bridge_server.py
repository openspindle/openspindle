"""Authenticated loopback transport for Fusion main-thread program requests.

No Autodesk objects are accessed here. The only callback into Fusion is the
thread-safe fireCustomEvent method captured by the add-in on the main thread.
"""

from dataclasses import dataclass, field
import errno
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import secrets
import select
import socket
import threading
import time
from urllib.parse import unquote
import uuid


HOST = "127.0.0.1"
PORT = 38764
DISCOVERY_PORT = 38765
PAIRING_SECONDS = 120
MAX_PAIRING_ATTEMPTS = 5
MAX_PAIRING_BYTES = 1024
MAX_HTTP_REQUESTS = 8
MAX_PENDING_REQUESTS = 4
MAX_PROGRAM_BYTES = 10 * 1024 * 1024
# The most mesh a setup's model may send, before encoding: its positions, normals and indices.
# Below OpenSpindle's 32 MiB for a part's GLB, which adds a little to them.
MAX_MODEL_BYTES = 30 * 1024 * 1024
LIST_SECONDS = 8
POST_SECONDS = 120
NC_EXTENSIONS = frozenset((".nc", ".cnc", ".gcode", ".tap", ".ngc"))
# The most OpenSpindle apps paired at once, such as an installed one and one in development.
MAX_PAIRINGS = 4
# Main-thread event info for a completed pairing; request events carry a UUID instead.
PAIRED = "paired"
# Main-thread event info for a send no OpenSpindle asked for in time, before its UUID.
UNANSWERED = "unanswered:"
_UUID = r"([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})"
# A setup sent with Send to OpenSpindle: what it is (GET), its NC (POST post), its part meshed in
# the design's coordinates (POST part), and the project it went to, kept in its document (POST
# link). A fixture sent with Send Fixture to OpenSpindle (kind "fixture"): what it is (GET), and
# its design as a tree of nodes (POST tree).
_SEND_PATH = re.compile(r"/v3/sends/" + _UUID + r"\Z")
_SEND_ACTION_PATH = re.compile(r"/v3/sends/" + _UUID + r"/(post|part|link|tree)\Z")
# Every setup of a design with toolpaths sent (POST), as Send to OpenSpindle sends them with none
# selected, the design opened first when it is not open: by its data file's id, percent-encoded.
# OpenSpindle's Home asks for it.
_SEND_DOCUMENT_PATH = re.compile(r"/v3/documents/([A-Za-z0-9._~%-]{1,1500})/send\Z")
# A setup of a design sent again (POST), as Send to OpenSpindle sends it: by its data file's id,
# percent-encoded, and the setup's id in it. OpenSpindle's Update from Fusion asks for it.
_SEND_SETUP_PATH = re.compile(r"/v3/documents/([A-Za-z0-9._~%-]{1,1500})/setups/([0-9]{1,18})/send\Z")
# A design's picture (GET), by its data file's id, percent-encoded, and the pixels it is drawn
# at when it is open in Fusion.
_THUMBNAIL_PATH = re.compile(
    r"/v3/documents/([A-Za-z0-9._~%-]{1,1500})/thumbnail\?width=([0-9]{1,4})&height=([0-9]{1,4})\Z"
)
# The pixels a side of a design's picture may be.
MIN_PICTURE_SIDE = 16
MAX_PICTURE_SIDE = 2048
# Requests that activate (or open) a document, one pending at a time.
_DOCUMENT_ACTIONS = frozenset(("send-post", "send-tree", "send-part", "send-setup", "send-document"))
# The designs of the active project listed at most (GET /v3/documents), and how long walking its
# folders may take: Fusion reads them from its cloud.
MAX_DOCUMENTS = 500
DOCUMENTS_SECONDS = 60
# A data file's id, at most this long.
MAX_DOCUMENT_ID = 500
# How long a thumbnail may take to come from Fusion's cloud, and how often Fusion is asked
# whether it has, in seconds; and the most a thumbnail may be, base64 (a 256 x 256 PNG is far less).
THUMBNAIL_SECONDS = 20
THUMBNAIL_POLL_SECONDS = 0.25
MAX_THUMBNAIL_CHARS = 2 * 1024 * 1024
# How long a send waits for OpenSpindle, as a connection request does.
SEND_SECONDS = 120
# The sends kept at once: the newest, while they last.
MAX_SENDS = 4
# The most setups one send has.
MAX_SEND_SETUPS = 64
# How long a send waits for a running OpenSpindle to ask for it before the user is told to open it.
SEND_ANSWER_SECONDS = 3
# A project path the add-in keeps in a document, at most this long.
MAX_PROJECT_PATH = 2048
_PAIRING_CODE = re.compile(r"[0-9]{6}\Z")
_TOKEN = re.compile(r"[A-Za-z0-9_-]{43}\Z")
_TOKEN_HASH = re.compile(r"[0-9a-f]{64}\Z")


def _token_hash(token):
    return hashlib.sha256(token.encode("ascii")).hexdigest()


class Pairings:
    """The OpenSpindle apps paired with this add-in, kept across Fusion sessions in `path`.

    Each app has a token of its own. Only a hash of each is stored, so the file alone connects
    nobody. The newest MAX_PAIRINGS stay: pairing another app beyond that forgets the oldest.
    Without a path, or when the file cannot be written, pairings last for this session only.
    """

    def __init__(self, path=None):
        self._path = Path(path) if path else None
        self._lock = threading.Lock()
        self._hashes = self._load()

    def _load(self):
        if self._path is None:
            return []
        try:
            data = json.loads(self._path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return []
        hashes = data.get("pairings") if isinstance(data, dict) else None
        if not isinstance(hashes, list):
            return []
        return [item for item in hashes if isinstance(item, str) and _TOKEN_HASH.fullmatch(item)][-MAX_PAIRINGS:]

    def _save(self):
        # Called holding _lock. Readable by this user only, and replaced whole.
        if self._path is None:
            return
        temporary = self._path.with_name(self._path.name + ".tmp")
        try:
            self._path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
            descriptor = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
            with os.fdopen(descriptor, "w", encoding="utf-8") as file:
                json.dump({"version": 1, "pairings": self._hashes}, file)
            os.replace(temporary, self._path)
        except OSError:
            try:
                temporary.unlink()
            except OSError:
                pass

    def add(self):
        token = secrets.token_urlsafe(32)
        with self._lock:
            self._hashes = [*self._hashes, _token_hash(token)][-MAX_PAIRINGS:]
            self._save()
        return token

    def accepts(self, token):
        digest = _token_hash(token)
        with self._lock:
            hashes = list(self._hashes)
        # Compares with every stored hash, so timing does not tell which matched.
        matched = False
        for stored in hashes:
            matched = secrets.compare_digest(stored, digest) or matched
        return matched

    def forget(self, token):
        digest = _token_hash(token)
        with self._lock:
            kept = [item for item in self._hashes if not secrets.compare_digest(item, digest)]
            if len(kept) != len(self._hashes):
                self._hashes = kept
                self._save()


@dataclass
class SendOffer:
    """A setup sent with Send to OpenSpindle, or a fixture with Send Fixture to OpenSpindle (its
    info's "kind" "fixture"): what OpenSpindle is told of it, until it expires."""

    request_id: str
    info: dict
    expires_at: int
    deadline: float
    fetched: threading.Event = field(default_factory=threading.Event)

    def metadata(self):
        return {"id": self.request_id, **self.info, "expiresAt": self.expires_at}

    def announcement(self):
        # A send's UDP offer. A setup's has the four keys every app reads; another kind adds its
        # "kind", which apps older than it ignore (they read offers of exactly four keys).
        offer = {"requestId": self.request_id, "expiresAt": self.expires_at}
        kind = self.info.get("kind")
        if kind:
            offer["kind"] = kind
        return offer


@dataclass
class PairingOffer:
    request_id: str
    code: str
    expires_at: int
    deadline: float
    attempts: int = 0

    def metadata(self):
        return {"requestId": self.request_id, "expiresAt": self.expires_at}


def _unique_json_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("Duplicate JSON property.")
        result[key] = value
    return result


class BridgeError(Exception):
    def __init__(self, status, message):
        super().__init__(message)
        self.status = status


def _error_payload(message):
    text = re.sub(r"[\x00-\x1f\x7f-\x9f\ud800-\udfff]", " ", str(message)).strip()
    return {"error": text[:500] or "Fusion could not complete the request."}


def _document_id(encoded):
    # A data file's id from its route, decoded: 1 to MAX_DOCUMENT_ID characters, no control ones.
    try:
        value = unquote(encoded, encoding="utf-8", errors="strict")
    except UnicodeError:
        value = ""
    if not 0 < len(value) <= MAX_DOCUMENT_ID or re.search(r"[\x00-\x1f\x7f-\x9f]", value):
        raise BridgeError(400, "Choose a Fusion design.")
    return value


def _connection_open(connection):
    try:
        # select() rejects descriptors numbered 1024 or higher, which every new connection
        # gets once a long Fusion session has leaked enough of its own. poll() has no such
        # limit; Windows has no poll(), and its select() limits a set's size, not numbers.
        if hasattr(select, "poll"):
            poller = select.poll()
            poller.register(connection, select.POLLIN)
            readable = poller.poll(0)
        else:
            readable, _, _ = select.select([connection], [], [], 0)
        # This protocol accepts exactly one request per connection, with its
        # complete body consumed before dispatch. EOF or extra input cancels it.
        return not readable
    except (OSError, ValueError):
        return False


@dataclass
class _MainThreadRequest:
    action: str
    program_id: str | None
    deadline: float
    connection: object
    payload: object = None
    done: threading.Event = field(default_factory=threading.Event)
    cancelled: bool = False
    started: bool = False
    response: tuple | None = None

    def ensure_live(self):
        if self.cancelled or not _connection_open(self.connection):
            raise BridgeError(499, "The OpenSpindle request was cancelled.")
        if time.monotonic() >= self.deadline:
            raise BridgeError(504, "Fusion did not finish in time. Finish any open Fusion dialog and try again.")


class MainThreadRequests:
    def __init__(self, fire_event):
        self._fire_event = fire_event
        self._lock = threading.Lock()
        self._pending = {}
        self._executing = False
        self._stopped = False

    def request(self, action, program_id, connection, payload=None):
        request_id = str(uuid.uuid4())
        if action in _DOCUMENT_ACTIONS:
            seconds = POST_SECONDS
        elif action == "documents":
            seconds = DOCUMENTS_SECONDS
        else:
            seconds = LIST_SECONDS
        request = _MainThreadRequest(action, program_id, time.monotonic() + seconds, connection, payload)
        with self._lock:
            if self._stopped:
                raise BridgeError(503, "The OpenSpindle bridge is stopping.")
            if len(self._pending) >= MAX_PENDING_REQUESTS or self._executing:
                raise BridgeError(409, "Fusion is handling another OpenSpindle request. Try again when it finishes.")
            # A second request that activates a document cannot queue behind an earlier one.
            if action in _DOCUMENT_ACTIONS and any(
                item.action in _DOCUMENT_ACTIONS for item in self._pending.values()
            ):
                raise BridgeError(409, "Fusion is already sending or posting a setup for OpenSpindle.")
            self._pending[request_id] = request
        try:
            try:
                # Fusion 2705.1.15 on macOS queues this event but returns False.
                # Only the main-thread handler's response confirms completion;
                # an undelivered event remains bounded by the request deadline.
                self._fire_event(request_id)
            except Exception as error:
                detail = type(error).__name__ + ": " + str(error)
                raise BridgeError(503, "Fusion could not schedule the request: " + detail) from None
            while not request.done.wait(0.05):
                request.ensure_live()
            return request.response
        finally:
            with self._lock:
                request.cancelled = True
                # An executing callback retains the busy gate until its finally
                # block, even when the caller has disconnected or timed out.
                if not request.started:
                    self._pending.pop(request_id, None)

    def execute(self, request_id, handler):
        # Called only by Fusion's custom event handler on its main thread.
        with self._lock:
            request = self._pending.get(request_id)
            if request is None or self._stopped or request.started:
                return
            if self._executing:
                request.response = (409, _error_payload("Fusion is still posting a setup. Try again when it finishes."))
                self._pending.pop(request_id, None)
                request.done.set()
                return
            request.started = True
            self._executing = True
        try:
            request.ensure_live()
            payload = handler(request.action, request.program_id, request.ensure_live, request.payload)
            request.ensure_live()
            response = (200, payload)
        except BridgeError as error:
            response = (error.status, _error_payload(error))
        except ValueError as error:
            response = (422, _error_payload(error))
        except Exception as error:
            response = (500, _error_payload("Fusion could not complete the request: " + str(error)))
        finally:
            with self._lock:
                self._executing = False
                self._pending.pop(request_id, None)
        # Stop and timed-out clients discard results, including a late native
        # postProcess result. The native call itself cannot safely be interrupted.
        if not request.cancelled:
            request.response = response
            request.done.set()

    def stop(self):
        with self._lock:
            self._stopped = True
            for request in self._pending.values():
                request.cancelled = True
                request.response = (503, _error_payload("The OpenSpindle bridge is stopping."))
                request.done.set()
            self._pending.clear()


class _SnapshotRequestHandler(BaseHTTPRequestHandler):
    # One request per connection; no keep-alive sockets survive add-in stop.
    protocol_version = "HTTP/1.0"
    server_version = "OpenSpindleBridge/3"
    sys_version = ""

    def setup(self):
        super().setup()
        self.connection.settimeout(5)

    def log_message(self, _format, *_args):
        # Never put pairing credentials or document paths in HTTP logs.
        pass

    def _send_json(self, status, payload):
        body = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        try:
            self.send_response(status)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(body)
        except (OSError, ValueError):
            pass

    def _is_local_request(self):
        if self.server.bridge.is_stopping():
            self._send_json(503, {"error": "The OpenSpindle bridge is stopping."})
            return False
        if self.headers.get_all("Host") != [f"{HOST}:{PORT}"]:
            self._send_json(403, {"error": "Invalid host."})
            return False
        if self.headers.get_all("Origin") is not None:
            self._send_json(403, {"error": "Browser requests are not supported."})
            return False
        return True

    def _bearer(self):
        authorization = self.headers.get_all("Authorization", [])
        if len(authorization) != 1 or not authorization[0].startswith("Bearer "):
            return None
        token = authorization[0][len("Bearer "):]
        return token if _TOKEN.fullmatch(token) else None

    def _is_authorized(self):
        token = self._bearer()
        if token is None or not self.server.bridge.pairings.accepts(token):
            self._send_json(401, {"error": "This OpenSpindle app is not connected."})
            return False
        return True

    def _fusion_request(self, action, program_id=None, payload=None):
        try:
            status, result = self.server.bridge.requests.request(action, program_id, self.connection, payload)
        except BridgeError as error:
            status, result = error.status, _error_payload(error)
        self._send_json(status, result)

    def do_GET(self):
        if not self._is_local_request():
            return
        if self.path == "/v1/pairing":
            offer = self.server.bridge.pending_pairing()
            if offer is None:
                self._send_json(404, {"error": "No connection request is pending."})
            else:
                self._send_json(200, offer)
            return
        if not self._is_authorized():
            return
        if self.path == "/v3/documents":
            if (
                self.headers.get_all("Transfer-Encoding") is not None
                or self.headers.get_all("Content-Length", ["0"]) != ["0"]
            ):
                self._send_json(400, {"error": "The document list request must not contain a body."})
                return
            # The designs of Fusion's active project, open or not.
            self._fusion_request("documents")
            return
        match = _THUMBNAIL_PATH.fullmatch(self.path)
        if match:
            if (
                self.headers.get_all("Transfer-Encoding") is not None
                or self.headers.get_all("Content-Length", ["0"]) != ["0"]
            ):
                self._send_json(400, {"error": "The thumbnail request must not contain a body."})
                return
            try:
                size = (int(match.group(2)), int(match.group(3)))
                if not all(MIN_PICTURE_SIDE <= side <= MAX_PICTURE_SIDE for side in size):
                    raise BridgeError(400, "The picture size must be 16 to 2048 pixels a side.")
                status, result = self._thumbnail(_document_id(match.group(1)), size)
            except BridgeError as error:
                status, result = error.status, _error_payload(error)
            self._send_json(status, result)
            return
        match = _SEND_PATH.fullmatch(self.path)
        if match:
            if (
                self.headers.get_all("Transfer-Encoding") is not None
                or self.headers.get_all("Content-Length", ["0"]) != ["0"]
            ):
                self._send_json(400, {"error": "Asking for a send must not contain a body."})
                return
            send = self.server.bridge.take_send(match.group(1))
            if send is None:
                self._send_json(410, {"error": "This send from Fusion expired. Send it to OpenSpindle again."})
            else:
                self._send_json(200, send)
            return
        self._send_json(404, {"error": "Unknown route. Update the OpenSpindle app and Fusion add-in together."})

    def _thumbnail(self, document_id, size):
        # A design open in Fusion is drawn there at `size`. Fusion fetches the thumbnail of another
        # from its cloud: its main thread is asked, briefly each time, until it has it, so other
        # requests go on meanwhile.
        deadline = time.monotonic() + THUMBNAIL_SECONDS
        while True:
            status, result = self.server.bridge.requests.request("thumbnail", document_id, self.connection, size)
            if status != 200:
                return status, result
            png = result.get("png")
            if isinstance(png, str) and 0 < len(png) <= MAX_THUMBNAIL_CHARS:
                return 200, {"id": document_id, "png": png}
            if not result.get("pending"):
                return 404, {"error": "This Fusion design has no thumbnail."}
            if time.monotonic() >= deadline:
                return 504, {"error": "Fusion did not get the design's thumbnail in time."}
            time.sleep(THUMBNAIL_POLL_SECONDS)
            if not _connection_open(self.connection):
                return 499, {"error": "The OpenSpindle request was cancelled."}

    def _read_json(self, max_bytes=MAX_PAIRING_BYTES):
        if self.headers.get_all("Content-Type") != ["application/json"]:
            raise BridgeError(415, "The request requires application/json.")
        lengths = self.headers.get_all("Content-Length", [])
        if (
            self.headers.get_all("Transfer-Encoding") is not None
            or len(lengths) != 1
            or not re.fullmatch(r"[0-9]{1,4}", lengths[0])
        ):
            raise BridgeError(400, "Invalid request length.")
        length = int(lengths[0])
        if not 0 < length <= max_bytes:
            raise BridgeError(413, "The request is too large.")
        try:
            body = self.rfile.read(length)
            if len(body) != length:
                raise ValueError("Incomplete request.")
            return json.loads(body.decode("utf-8", errors="strict"), object_pairs_hook=_unique_json_object)
        except (ValueError, UnicodeError, OSError):
            raise BridgeError(400, "Invalid JSON request.") from None

    def do_DELETE(self):
        # Disconnecting an app: Fusion forgets its token.
        if not self._is_local_request():
            return
        if self.path != "/v1/pairing":
            self._send_json(404, {"error": "Unknown route. Update the OpenSpindle app and Fusion add-in together."})
            return
        if not self._is_authorized():
            return
        if (
            self.headers.get_all("Transfer-Encoding") is not None
            or self.headers.get_all("Content-Length", ["0"]) != ["0"]
        ):
            self._send_json(400, {"error": "Disconnecting must not contain a body."})
            return
        self.server.bridge.pairings.forget(self._bearer())
        self._send_json(200, {})

    def do_POST(self):
        if not self._is_local_request():
            return
        pairing = self.path == "/v1/pairing"
        if not pairing and not self._is_authorized():
            return
        send = _SEND_ACTION_PATH.fullmatch(self.path)
        document = _SEND_DOCUMENT_PATH.fullmatch(self.path)
        resend = _SEND_SETUP_PATH.fullmatch(self.path)
        if not pairing and not send and not document and not resend:
            self._send_json(404, {"error": "Unknown route. Update the OpenSpindle app and Fusion add-in together."})
            return
        try:
            if send:
                self._send_action(send.group(1), send.group(2))
                return
            if resend:
                document_id = _document_id(resend.group(1))
                payload = self._read_json()
                if not isinstance(payload, dict) or payload:
                    raise BridgeError(400, "Sending a setup again requires an empty JSON object.")
                self._fusion_request("send-setup", document_id, int(resend.group(2)))
                return
            if document:
                document_id = _document_id(document.group(1))
                payload = self._read_json()
                if not isinstance(payload, dict) or payload:
                    raise BridgeError(400, "Sending a design's setups requires an empty JSON object.")
                self._fusion_request("send-document", document_id)
                return
            payload = self._read_json()
            if (
                not isinstance(payload, dict)
                or set(payload) != {"requestId", "code"}
                or not isinstance(payload["requestId"], str)
                or len(payload["requestId"]) != 36
                or not isinstance(payload["code"], str)
                or not _PAIRING_CODE.fullmatch(payload["code"])
            ):
                raise BridgeError(400, "Invalid pairing request.")
            status, result = self.server.bridge.complete_pairing(payload["requestId"], payload["code"])
            self._send_json(status, result)
        except BridgeError as error:
            self._send_json(error.status, _error_payload(error))


    def _send_action(self, send_id, action):
        # The send's NC and part are posted and meshed on Fusion's main thread, as a program's are;
        # its project link is kept in its document there.
        if not self.server.bridge.has_send(send_id):
            raise BridgeError(410, "This send from Fusion expired. Send it to OpenSpindle again.")
        if action == "link":
            payload = self._read_json(MAX_PROJECT_PATH * 4 + 64)
            path = payload.get("path") if isinstance(payload, dict) and set(payload) == {"path"} else None
            if not isinstance(path, str) or not 0 < len(path) <= MAX_PROJECT_PATH:
                raise BridgeError(400, "Linking requires the project's path.")
            self._fusion_request("send-link", send_id, path)
            return
        # tree: the fixture's design as a tree of nodes. post and part take which of a send of
        # several setups, {"setup": i}; an empty object is its first.
        payload = self._read_json()
        if not isinstance(payload, dict):
            raise BridgeError(400, "Posting requires a JSON object.")
        if not payload:
            self._fusion_request("send-" + action, send_id)
            return
        setup = payload.get("setup")
        if (
            action not in ("post", "part")
            or set(payload) != {"setup"}
            or not isinstance(setup, int)
            or isinstance(setup, bool)
            or not 0 <= setup < MAX_SEND_SETUPS
        ):
            raise BridgeError(400, "Posting requires an empty JSON object, or the setup to post.")
        self._fusion_request("send-" + action, send_id, setup)


class _SnapshotHTTPServer(ThreadingHTTPServer):
    # On macOS and Linux, SO_REUSEADDR lets a restarted add-in listen again while its last
    # connections linger in TIME_WAIT, and still refuses a second listener on the port. On
    # Windows it would let another process take the port, so it stays off there.
    allow_reuse_address = os.name != "nt"
    daemon_threads = True
    block_on_close = False

    def __init__(self, *args):
        self._requests_lock = threading.Lock()
        self._requests = set()
        self._request_slots = threading.BoundedSemaphore(MAX_HTTP_REQUESTS)
        super().__init__(*args)

    def get_request(self):
        request, address = super().get_request()
        with self._requests_lock:
            self._requests.add(request)
        return request, address

    def process_request(self, request, address):
        if not self._request_slots.acquire(blocking=False):
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, address)
        except Exception:
            self._request_slots.release()
            raise

    def process_request_thread(self, request, address):
        try:
            super().process_request_thread(request, address)
        finally:
            self._request_slots.release()

    def close_request(self, request):
        try:
            super().close_request(request)
        finally:
            with self._requests_lock:
                self._requests.discard(request)

    def server_close(self):
        super().server_close()
        # shutdown() stops acceptance before this runs. Interrupt reads from
        # clients that trickle bytes so they cannot keep the add-in alive.
        with self._requests_lock:
            requests = list(self._requests)
            self._requests.clear()
        for request in requests:
            try:
                request.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            request.close()

    def handle_error(self, _request, _client_address):
        # Socket timeouts and disconnected clients need no Fusion UI action.
        pass


# How long a starting add-in waits for the port while an add-in stopping (Fusion reloading
# it) lets go of it, and how often it tries.
LISTEN_WAIT_SECONDS = 5
LISTEN_RETRY_SECONDS = 0.25


def _listen():
    # The bridge's server on PORT, waiting a little while another add-in still holds the port;
    # an OSError that says so when it keeps holding it.
    deadline = time.monotonic() + LISTEN_WAIT_SECONDS
    while True:
        try:
            return _SnapshotHTTPServer((HOST, PORT), _SnapshotRequestHandler)
        except OSError as error:
            if error.errno != errno.EADDRINUSE:
                raise
            if time.monotonic() >= deadline:
                raise OSError(
                    error.errno,
                    f"Port {PORT} is still in use, most likely by an OpenSpindle Bridge that is "
                    "still running in Fusion. Stop it under Utilities › Add-Ins › Scripts and "
                    "Add-Ins, or restart Fusion, then run the add-in again.",
                ) from error
            time.sleep(LISTEN_RETRY_SECONDS)


class SnapshotBridge:
    def __init__(self, fire_event, pairings_path=None):
        self.pairings = Pairings(pairings_path)
        self._fire_event = fire_event
        self.requests = MainThreadRequests(fire_event)
        self._pairing_lock = threading.Lock()
        self._pairing = None
        self._sends_lock = threading.Lock()
        self._sends = {}
        self._stopping = threading.Event()
        self._announcement_changed = threading.Event()
        self._server = _listen()
        self._server.bridge = self
        self._thread = threading.Thread(
            target=self._server.serve_forever,
            name="OpenSpindleFusionBridge",
            daemon=True,
        )
        self._announcement_thread = threading.Thread(
            target=self._announce_pairing,
            name="OpenSpindlePairingAnnouncements",
            daemon=True,
        )

    def begin_pairing(self):
        with self._pairing_lock:
            if self._stopping.is_set():
                raise ValueError("The OpenSpindle bridge is stopping.")
            offer = PairingOffer(
                str(uuid.uuid4()),
                f"{secrets.randbelow(1_000_000):06d}",
                int(time.time() * 1000) + PAIRING_SECONDS * 1000,
                time.monotonic() + PAIRING_SECONDS,
            )
            self._pairing = offer
        self._announcement_changed.set()
        return offer.code

    def is_stopping(self):
        return self._stopping.is_set()

    def begin_send(self, info):
        """Records a setup sent to OpenSpindle; `info` is what OpenSpindle is told of it. The
        offer is announced until OpenSpindle asks for it or it expires. Returns its id."""
        with self._sends_lock:
            if self._stopping.is_set():
                raise ValueError("The OpenSpindle bridge is stopping.")
            send = SendOffer(
                str(uuid.uuid4()),
                dict(info),
                int(time.time() * 1000) + SEND_SECONDS * 1000,
                time.monotonic() + SEND_SECONDS,
            )
            self._sends[send.request_id] = send
            while len(self._sends) > MAX_SENDS:
                self._sends.pop(next(iter(self._sends)))
        self._announcement_changed.set()
        return send.request_id

    def _active_sends(self):
        # Called only while holding _sends_lock.
        now = time.monotonic()
        for request_id in [key for key, send in self._sends.items() if now >= send.deadline]:
            self._sends.pop(request_id)
        return self._sends

    def has_send(self, request_id):
        with self._sends_lock:
            return request_id in self._active_sends()

    def take_send(self, request_id):
        """What OpenSpindle is told of a send it asks for, which then needs no app opened."""
        with self._sends_lock:
            send = self._active_sends().get(request_id)
            if send is None:
                return None
            send.fetched.set()
            return send.metadata()

    def wait_for_send(self, request_id, seconds):
        """Whether OpenSpindle asked for the send within `seconds`."""
        with self._sends_lock:
            send = self._active_sends().get(request_id)
        return send is not None and send.fetched.wait(seconds)

    def watch_send(self, request_id):
        """Tells the main thread (UNANSWERED and the id) when no OpenSpindle asks for the send
        soon, while it still waits. Blocks; run it on its own thread."""
        if self.wait_for_send(request_id, SEND_ANSWER_SECONDS):
            return
        if self.has_send(request_id) and not self._stopping.is_set():
            self._fire_event(UNANSWERED + request_id)

    def _send_offers(self):
        with self._sends_lock:
            return [
                send.announcement()
                for send in self._active_sends().values()
                if not send.fetched.is_set()
            ]

    def _active_pairing(self):
        # Called only while holding _pairing_lock. Wall-clock changes must not
        # extend the time in which a six-digit code can be guessed.
        if self._pairing is not None and time.monotonic() >= self._pairing.deadline:
            self._pairing = None
        return self._pairing

    def pending_pairing(self):
        with self._pairing_lock:
            offer = self._active_pairing()
            if offer is None or offer.attempts >= MAX_PAIRING_ATTEMPTS:
                return None
            return offer.metadata()

    def complete_pairing(self, request_id, code):
        with self._pairing_lock:
            offer = self._active_pairing()
            if offer is None or offer.request_id != request_id:
                return 410, {"error": "The connection request expired or is no longer available."}
            if offer.attempts >= MAX_PAIRING_ATTEMPTS:
                return 429, {"error": "Too many attempts. Connect to OpenSpindle again in Fusion."}
            if not secrets.compare_digest(offer.code, code):
                offer.attempts += 1
                if offer.attempts >= MAX_PAIRING_ATTEMPTS:
                    self._announcement_changed.set()
                    return 429, {"error": "Too many attempts. Connect to OpenSpindle again in Fusion."}
                return 401, {"error": "The code does not match the one shown in Fusion."}
            self._pairing = None
            self._announcement_changed.set()
        try:
            # The code is used up, so the add-in closes the dialog showing it.
            self._fire_event(PAIRED)
        except Exception:
            # A dialog left open is harmless: the user closes it.
            pass
        # Each app gets a token of its own, kept across Fusion sessions. Opening or
        # failing a new connection request cannot revoke an already paired app.
        return 200, {"token": self.pairings.add()}

    def _announce_pairing(self):
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as announcement:
            announcement.bind((HOST, 0))
            announcement.settimeout(1)
            while not self._stopping.is_set():
                self._announcement_changed.clear()
                offer = self.pending_pairing()
                payloads = [
                    {"type": "openspindle.fusion.send", "version": 1, **send}
                    for send in self._send_offers()
                ]
                if offer is not None:
                    payloads.insert(0, {"type": "openspindle.fusion.pairing", "version": 1, **offer})
                for payload in payloads:
                    try:
                        announcement.sendto(
                            json.dumps(payload, separators=(",", ":")).encode("utf-8"),
                            (HOST, DISCOVERY_PORT),
                        )
                    except OSError:
                        # OpenSpindle may not be running yet. The next tick
                        # retries the announcement without extending its life.
                        pass
                self._announcement_changed.wait(timeout=1)

    def start(self):
        self._thread.start()
        self._announcement_thread.start()

    def stop(self):
        self._stopping.set()
        self.requests.stop()
        self._announcement_changed.set()
        with self._pairing_lock:
            self._pairing = None
        with self._sends_lock:
            self._sends.clear()
        if self._announcement_thread.is_alive():
            self._announcement_thread.join(timeout=2)
        if self._thread.is_alive():
            self._server.shutdown()
            self._thread.join(timeout=6)
        self._server.server_close()
