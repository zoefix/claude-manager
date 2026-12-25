"""Who is signed in, how a sign-in ends, and the quota: made-up sign-ins against a made-up OpenAI on loopback.

Relied on by crates/cm-daemon/src/codex/reading.rs, crates/cm-daemon/src/codex/reading/limits.rs,
crates/cm-daemon/src/codex/sign_in.rs, crates/cm-daemon/src/codex/look.rs
"""
import base64
import json
import threading
import time
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from bed.client import PATIENCE
from bed.events import message
from bed.model import Reply
from bed.scene import Scene

PORT = 8124
HOST = f"http://127.0.0.1:{PORT}"
SOON = int(time.time()) + 3600
WEEK = SOON + 6 * 86400
SECRET = ("apiKey", "authToken", "accessToken", "userCode")


def masked(value):
    """Without what a sign-in carries: keys, codes, and the parameters of its address."""
    if isinstance(value, list):
        return [masked(each) for each in value]
    if not isinstance(value, dict):
        return value
    kept = {}
    for name, each in value.items():
        if name in SECRET and isinstance(each, str):
            each = "…"
        elif name == "authUrl" and isinstance(each, str):
            each = each.split("?")[0]
        kept[name] = masked(each)
    return kept


class Quiet(Scene):
    def record(self, client, side, said):
        super().record(client, side, masked(said))


def token(**claims):
    part = lambda fields: base64.urlsafe_b64encode(json.dumps(fields).encode()).decode().rstrip("=")
    return ".".join([part({"alg": "none", "typ": "JWT"}), part(claims), "bWFkZS11cA"])


class OpenAI:
    """Signs in whoever comes, tells the quota it is given, and renews until it is told not to."""

    def __init__(self):
        self.plan = "plus"
        self.email = "zoe@example.com"
        self.refusal = None  # (status, code) of a renewal that is turned down
        self.is_up = True  # whether anything but the sign-in itself is answered
        self.is_taken = True  # whether what it signed in with is still good
        self.usage = {}
        server = ThreadingHTTPServer(("127.0.0.1", PORT), self._handler())
        server.daemon_threads = True
        threading.Thread(target=server.serve_forever, daemon=True).start()

    def tokens(self):
        who = {"chatgpt_plan_type": self.plan, "chatgpt_user_id": "user-made-up",
               "chatgpt_account_id": "account-made-up"}
        end = int(time.time()) + 3600
        return {"id_token": token(email=self.email, exp=end, **{"https://api.openai.com/auth": who}),
                "access_token": token(exp=end, **{"https://api.openai.com/auth": who}), "refresh_token": "made-up"}

    def _handler(openai):
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def whole(self, status, body):
                data = json.dumps(body).encode()
                self.send_response(status)
                self.send_header("content-type", "application/json")
                self.send_header("content-length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                path = self.path.split("?")[0]
                if not openai.is_up:
                    return self.whole(503, {"detail": "made up by the test bed"})
                if not openai.is_taken:
                    return self.whole(401, {"error": {"code": "token_expired", "message": "made up by the test bed"}})
                if path.endswith("/accounts/check"):
                    return self.whole(200, {"accounts": [{"id": "account-made-up", "name": "Made up",
                                                          "workspace_backend_origin": "https://chatgpt.com",
                                                          "account_routing_override": "NO_CONSTRAINT"}]})
                if path.endswith("/usage"):
                    return self.whole(200, {"account_id": "account-made-up", "user_id": "user-made-up",
                                            "plan_type": openai.plan, **openai.usage})
                self.whole(404, {"detail": "not made up"})

            def do_POST(self):
                raw = self.rfile.read(int(self.headers.get("content-length", 0))).decode()
                path = self.path.split("?")[0]
                kind = (urllib.parse.parse_qs(raw).get("grant_type") or [""])[0]
                if not kind and raw.startswith("{"):
                    kind = json.loads(raw).get("grant_type", "")
                if path.endswith("/oauth/token"):
                    if kind == "refresh_token" and openai.refusal:
                        status, code = openai.refusal
                        return self.whole(status, {"error": {"code": code, "message": "made up by the test bed"}})
                    if kind in ("authorization_code", "refresh_token"):
                        return self.whole(200, openai.tokens())
                self.whole(404, {"detail": "not made up"})
        return Handler


def window(used, hours, resets):
    return {"used_percent": used, "limit_window_seconds": hours * 3600,
            "reset_after_seconds": resets - int(time.time()), "reset_at": resets}


def limits(primary, secondary=None, allowed=True):
    return {"allowed": allowed, "limit_reached": not allowed, "primary_window": primary, "secondary_window": secondary}


openai = OpenAI()
s = Quiet("account", model="gpt-5.5", top=f'chatgpt_base_url = "{HOST}/backend-api"',
          more="requires_openai_auth = true")
env = {"CODEX_APP_SERVER_LOGIN_ISSUER": HOST, "CODEX_REFRESH_TOKEN_URL_OVERRIDE": f"{HOST}/oauth/token",
       "CODEX_REVOKE_TOKEN_URL_OVERRIDE": f"{HOST}/oauth/revoke"}
a = s.app(env=env)


def read(client, **params):
    return client.ask("account/read", params).get("result") or {}


def account(client, **params):
    return read(client, **params).get("account")


def kept(client):
    """What it still holds of a sign-in, without the sign-in itself."""
    answer = client.ask("getAuthStatus", {"includeToken": False, "refreshToken": False})
    return (answer.get("result") or {}).get("authMethod")


def quota(client):
    return client.ask("account/rateLimits/read", {})


def told_window(said):
    return said and (said["usedPercent"], said["windowDurationMins"], said["resetsAt"])


def told_limits(said):
    """What the app reads of a quota."""
    return [told_window(said["primary"]), told_window(said["secondary"]), said["planType"],
            said["rateLimitReachedType"], said["spendControlReached"], said["credits"]]


def follow(address):
    """What the account's browser does once the person said yes on OpenAI's page."""
    asked = urllib.parse.urlsplit(address)
    fields = urllib.parse.parse_qs(asked.query)
    back = fields["redirect_uri"][0]
    s.same("the page is where the app expects it", asked.path, "/oauth/authorize")
    s.check("it leads back to Linux itself", back.startswith(("http://127.0.0.1:", "http://localhost:")))
    query = urllib.parse.urlencode({"code": "made-up", "state": fields["state"][0]})
    with urllib.request.urlopen(f"{back}?{query}", timeout=PATIENCE) as page:
        s.same("which answers the browser", page.status, 200)


def sign_in(client):
    """Whether it succeeded, by what the server says of itself."""
    since = client.mark()
    started = client.result("account/login/start", {"type": "chatgpt"})
    follow(started["authUrl"])
    done = client.until("account/login/completed", since)
    s.same("it says which sign-in is over", done and done["params"]["loginId"], started["loginId"])
    updated = client.until("account/updated", since)
    s.same("and that the account is another", updated and updated["params"]["authMode"], "chatgpt")
    return bool(done and done["params"]["success"])


s.step("nobody is signed in")
none = read(a)
s.same("no account, and one is needed", (none.get("account"), none.get("requiresOpenaiAuth")), (None, True))
s.same("nothing is kept", kept(a), None)
s.check("no quota without a sign-in", "error" in quota(a))

s.step("with an API key")
since = a.mark()
a.result("account/login/start", {"type": "apiKey", "apiKey": "made-up"})
a.until("account/updated", since)
s.same("a key names nobody", account(a), {"type": "apiKey"})
s.same("a key is kept", kept(a), "apikey")
s.check("a key has no quota", "error" in quota(a))
a.result("account/logout")
s.same("signed out of it", account(a), None)

s.step("with ChatGPT")
s.check("signed in", sign_in(a))
who = account(a) or {}
s.same("it says who and with which plan", (who.get("type"), who.get("email"), who.get("planType")),
       ("chatgpt", openai.email, "plus"))
s.same("the sign-in is kept", kept(a), "chatgpt")

FIVE_HOURS, A_WEEK = (42, 300, SOON), (5, 10080, WEEK)
LEFT = {"hasCredits": True, "unlimited": False, "balance": "120"}
for title, usage, wanted in (
        ("two windows", {"rate_limit": limits(window(42, 5, SOON), window(5, 168, WEEK))},
         [FIVE_HOURS, A_WEEK, "plus", None, None, None]),
        ("a week alone, in the first place", {"rate_limit": limits(window(5, 168, WEEK))},
         [A_WEEK, None, "plus", None, None, None]),
        ("a month alone", {"rate_limit": limits(window(9, 720, WEEK))},
         [(9, 43200, WEEK), None, "plus", None, None, None]),
        ("used up", {"rate_limit": limits(window(97, 5, SOON), window(5, 168, WEEK), allowed=False),
                     "rate_limit_reached_type": {"type": "rate_limit_reached"}},
         [(97, 300, SOON), A_WEEK, "plus", "rate_limit_reached", None, None]),
        ("used up, credits left", {"rate_limit": limits(window(100, 5, SOON), window(5, 168, WEEK), allowed=False),
                                   "rate_limit_reached_type": {"type": "rate_limit_reached"},
                                   "credits": {"has_credits": True, "unlimited": False, "balance": "120"}},
         [(100, 300, SOON), A_WEEK, "plus", "rate_limit_reached", None, LEFT]),
        ("the member's share is spent", {"rate_limit": limits(window(42, 5, SOON), window(5, 168, WEEK)),
                                         "spend_control": {"reached": True}},
         [FIVE_HOURS, A_WEEK, "plus", None, True, None]),
        ("another bucket beside it", {"rate_limit": limits(window(42, 5, SOON), window(5, 168, WEEK)),
                                      "additional_rate_limits": [{
                                          "limit_name": "codex_other", "metered_feature": "codex_other",
                                          "rate_limit": limits(window(88, 1, SOON))}]},
         [FIVE_HOURS, A_WEEK, "plus", None, None, None]),
        ("no window at all", {"rate_limit": None}, [None, None, "plus", None, None, None])):
    openai.usage = usage
    said = quota(a)["result"]
    s.same(f"the quota: {title}", told_limits(said["rateLimits"]), wanted)
    s.same("  the same by its name", told_limits(said["rateLimitsByLimitId"]["codex"]), wanted)

s.step("what a turn tells of it")
s.model.reply(Reply(message("fine", "m1"), headers={
    "x-codex-primary-used-percent": "43.6", "x-codex-primary-window-minutes": "300",
    "x-codex-primary-reset-at": str(SOON)}))
since = a.mark()
s.say(a, s.thread(a), "one")
told = [told_limits(note["rateLimits"]) for note in s.named(a, since, "account/rateLimits/updated")]
s.same("the window the model's answer named, and nothing else", told[-1:],
       [[(44, 300, SOON), None, None, None, None, None]])

s.step("a renewal that fails for a while")
openai.refusal = (500, "server_error")
s.same("still signed in", (account(a, refreshToken=True) or {}).get("type"), "chatgpt")
s.same("still kept", kept(a), "chatgpt")

s.step("OpenAI will not renew it")
openai.refusal = (401, "refresh_token_expired")
ended = read(a, refreshToken=True)
s.same("no account, as when nobody ever signed in",
       (ended.get("account"), ended.get("requiresOpenaiAuth")), (None, True))
s.same("the same when it is read again", account(a), None)
s.same("but the sign-in is still kept", kept(a), "chatgpt")
s.check("the quota is still told while the old one lasts", "result" in quota(a))
openai.is_taken = False
refused = quota(a).get("error") or {}
s.check("and once it does not, refused in words the app knows", "401 Unauthorized" in refused.get("message", ""))
s.same("who it is stays untold", account(a), None)

s.step("the server started anew with it, while the old one lasts")
openai.is_taken = True
b = s.app("b", env=env)
s.same("somebody, until it tries to renew", (account(b) or {}).get("type"), "chatgpt")
s.same("nobody once it tried", account(b, refreshToken=True), None)
s.same("kept all the same", kept(b), "chatgpt")
b.end()

s.step("the server started anew with it, and OpenAI takes neither")
openai.is_taken = False
c = s.app("c", env=env)
# It says nobody at once where it found that out by itself first.
s.same("asked once, it cannot tell, or names nobody", account(c), None)
answer = c.ask("account/read", {})
s.same("asked again, it says that it is nobody", answer.get("result", {}).get("account", answer), None)
s.same("kept all the same", kept(c), "chatgpt")
c.end()

s.step("signed in again")
openai.refusal, openai.is_taken = None, True
s.check("signed in", sign_in(a))
s.same("it says who", (account(a) or {}).get("email"), openai.email)

s.step("the server started anew while OpenAI cannot be reached")
openai.is_up = False
d = s.app("d", env=env)
s.check("it does not say who, nor that nobody is", "error" in d.ask("account/read", {}))
s.same("the sign-in is kept", kept(d), "chatgpt")
s.check("no quota meanwhile", "error" in quota(d))
openai.is_up = True
s.same("it says who once it can", (account(d) or {}).get("email"), openai.email)
d.end()

s.step("a plan nobody knows")
openai.plan = "galaxy"
s.check("signed in", sign_in(a))
s.same("it reads as unknown", (account(a) or {}).get("planType"), "unknown")

s.step("signed out")
since = a.mark()
a.result("account/logout")
s.check("the server says that the account is another", a.until("account/updated", since))
s.same("nobody", account(a), None)
s.same("nothing is kept", kept(a), None)
s.end()
