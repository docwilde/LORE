# SPDX-License-Identifier: AGPL-3.0-only
"""Secret scrubbing -- the ingest choke point.

Every place a transcript or a model's own output is about to be written to
persistent state (the FTS index) or re-sent to a model (a deriver/dreamer
prompt built from a digest) MUST pass its text through scrub_secrets() first.
That is the entire contract of this module: nothing downstream can be
trusted to have scrubbed on its own, so store.py, deriver.py and dialectic
callers all route through the single scrub_secrets() defined here rather
than reimplementing any part of it.

Ordering inside SECRET_PATTERNS is load-bearing: PEM before the base64 run (a
key body IS one long base64 run), sk-or-v1 before the generic sk- prefix
(which would eat it under the wrong label), hex before base64 (hex is a
subset of the base64 alphabet). See scrub_secrets() below for the rest.

The Rust scrubber (rust/lore-core/src/scrub.rs) runs the same patterns from
rust/lore-core/src/scrub_patterns.json, in the same order. tests/
test_scrub_gaps.py fails when a pattern's source, flags or position differs
between the two, so a change here is a change in both files.
"""

import re


__all__ = [
    'SECRET_PATTERNS',
    'COOKIE_HEADER',
    'HEADER_SECRET',
    'FLAG_SECRET_QUOTED',
    'FLAG_SECRET',
    'CURL_USER_QUOTED',
    'CURL_USER',
    'MYSQL_PASS_QUOTED',
    'MYSQL_PASS',
    'KV_SECRET_QUOTED',
    'KV_SECRET',
    'REFERENCE_SHAPES',
    'HEX_RUN',
    'HEX_KEY',
    'BASE64_RUN',
    'scrub_secrets',
]

SECRET_PATTERNS: list[tuple[str, re.Pattern]] = [
    ("pem", re.compile(r"-----BEGIN [^-]+-----.*?-----END [^-]+-----", re.DOTALL)),
    # JWT before the generic base64/hex rules: three base64url segments dotted.
    ("jwt", re.compile(r"eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}")),
    # Credentials embedded in a connection string. The password may itself
    # contain '/' or '@'; the host delimiter is the last '@' followed by a
    # hostname (including a bracketed IPv6 literal). A URL in prose may end
    # at whitespace rather than at the end of the whole message.
    ("conn-string", re.compile(
        r"[a-z][a-z0-9+.\-]*://[^\s:/@]+:[^\s]+@"
        r"(?=(?:\[[^\]\s]+\]|[^\s/?#:@]+)(?::\d+)?(?:[/?#\s),;]|$))",
        re.IGNORECASE)),
    ("openrouter", re.compile(r"sk-or-v1-[a-f0-9]+")),
    # stripe/openai-style live/test secret + restricted keys (underscore form)
    ("provider-secret", re.compile(r"\b[rs]k_(?:live|test)_[A-Za-z0-9]{16,}")),
    # `_` as well as `-`: OpenAI's project keys spell themselves `sk-proj_...`,
    # and a class that stopped at the underscore matched only `sk-proj`, which
    # is too short to trip the {16,} floor. The key then fell through to the
    # base64 rule, which redacted the body and left `sk-proj_` standing --
    # and, under 40 characters of body, left the whole key standing.
    ("api-key", re.compile(r"sk-[A-Za-z0-9_-]{16,}")),
    # AKIA: a long-term access key. ASIA: a temporary one.
    ("aws", re.compile(r"A(?:KIA|SIA)[A-Z0-9]{16}")),
    ("github-pat", re.compile(r"\bgithub_pat_[A-Za-z0-9_]{40,}")),
    ("github", re.compile(r"gh[posru]_[A-Za-z0-9]{36,}")),
    # Personal, deploy, runner, CI job, trigger, feed, SCIM, agent and mail
    # tokens. A routable one goes on after a dot.
    ("gitlab", re.compile(
        r"\bgl(?:pat|dt|rt|cbt|ptt|ft|soat|agent|imt)-[A-Za-z0-9_-]{20,}(?:\.[A-Za-z0-9_-]+)*")),
    ("huggingface", re.compile(r"\bhf_[A-Za-z0-9]{30,}")),
    ("gcp", re.compile(r"AIza[A-Za-z0-9_-]{35}")),
    ("slack", re.compile(r"xox[baprs]-[A-Za-z0-9-]{10,}")),
    ("slack-app", re.compile(r"xapp-[0-9]-[A-Za-z0-9-]{20,}")),
    ("npm", re.compile(r"npm_[A-Za-z0-9]{36}")),
    ("pypi", re.compile(r"pypi-AgEIcHlwaS[A-Za-z0-9_-]{16,}")),
    ("cloudflare", re.compile(r"cfat_[A-Za-z0-9]{20,}")),
    ("bearer", re.compile(r"Bearer\s+[A-Za-z0-9._~+/-]{20,}")),
    ("basic-auth", re.compile(r"Basic\s+[A-Za-z0-9+/]{16,}={0,2}")),
    # `https://TOKEN@host/repo.git`: a token in place of the user name, with no
    # colon that `conn-string` could go by. Shorter ones are user names.
    ("url-token", re.compile(r"https?://[A-Za-z0-9_.~%+-]{16,}@(?=[A-Za-z0-9\[])")),
]


# Secrets that arrive as part of a command line or an HTTP exchange rather than
# as `NAME=value`. Each shape below was a gap the KV rules below cannot close,
# because they key on an underscored or concatenated name and a separator
# that is `=` or `:` right after it.
#
#   * COOKIE_HEADER. A `Cookie:` request header or `Set-Cookie:` response
#     header carries session ids and tokens under names no list can predict.
#     The whole value is redacted, to the end of the line. That includes any
#     text after the header on the same line (`curl -H "Cookie: a=b" URL`
#     loses its URL); a cookie value can hold `;`, `=` and spaces, so no
#     shorter delimiter is safe.
#   * HEADER_SECRET. `x-api-key: V`, `X-Auth-Token: V`, `X-Api-Token: V`,
#     `Api-Key: V`. KV_SECRET sees none of the `-key` names (`_key` needs the
#     underscore) and skips values under eight characters for the `-token`
#     names. The name must stand alone: `my-api-key:` is not a header.
#   * FLAG_SECRET[_QUOTED]. `--token VALUE`, `--password VALUE` and the rest
#     of _FLAG_NAMES, with the value after whitespace or `=`. The name has to
#     END at the separator: `--token-count 5` and `--tokenizer x` are other
#     flags, and a name that is merely a prefix of a longer word never
#     matches. `--api-key=V` and `--private-key=V` were not covered either.
#     A value that starts with `--` is the next flag, not a value.
#
# None of the three has the eight-character floor KV_SECRET has. That floor
# keeps `token: yes` in prose; here the name is a hyphenated flag or a header
# name that is only ever followed by its value.
_FLAG_NAMES = (
    r"(?:token|password|secret|api[-_]key|apikey|access[-_]token|auth[-_]token"
    r"|client[-_]secret|private[-_]key)"
)
# Whitespace on the same line (a `\`-newline continuation included) or `=`.
_FLAG_SEP = r"((?:[ \t]+(?:\\\r?\n[ \t]*)?|=))"

COOKIE_HEADER = re.compile(
    r"(?<![\w-])((?:set-)?cookie)([\"']?[ \t]*:[ \t]*)([^\r\n]+)",
    re.IGNORECASE,
)

HEADER_SECRET = re.compile(
    r"(?<![\w-])((?:x-)?(?:api-key|api-token|auth-token))"
    r"([\"']?[ \t]*:[ \t]*[\"']?)"
    r"([^\s\"'`]+)",
    re.IGNORECASE,
)

FLAG_SECRET_QUOTED = re.compile(
    r"(?<![\w-])(--" + _FLAG_NAMES + r")" + _FLAG_SEP +
    r"([\"'])((?:\\.|(?!\3)[^\\])*)\3",
    re.IGNORECASE | re.DOTALL,
)

FLAG_SECRET = re.compile(
    r"(?<![\w-])(--" + _FLAG_NAMES + r")" + _FLAG_SEP +
    r"(?![\"'])(?!--)(\S+)",
    re.IGNORECASE,
)

# Commands that take a password in a short option.
#
#   * CURL_USER[_QUOTED]. `curl -u name:password`, also `-sSu`, `--user` and
#     `--proxy-user`. The name stays. Only after `curl` on the same line:
#     `docker run -u 1000:1000` is no secret.
#   * MYSQL_PASS[_QUOTED]. `mysql -pPASSWORD`, `mysqldump`, `mariadb-dump` and
#     so on. The password follows `-p` with no space: `-p name` asks for one.
#
# _to_option goes from the command to its option without passing the same
# command again, so that no part of a line is read twice.
def _to_option(command: str) -> str:
    return r"(?:\\\r?\n|(?!" + command + r")[^\r\n])*?"


_CURL = r"(?<![\w-])curl(?![\w-])"
_CURL_USER = (
    r"(" + _CURL + _to_option(_CURL) +
    r"(?<![\w-])(?:-[sSkLfiIvgGnNOJjlRaZ#0-46]*[uU]|--(?:proxy-)?user(?![\w-])))"
    r"((?:[ \t]*(?:\\\r?\n[ \t]*)?|=))"
)
CURL_USER_QUOTED = re.compile(
    _CURL_USER + r"([\"'])([^:\"'\r\n]*:)((?:\\.|(?!\3)[^\\\r\n])*)\3"
)
CURL_USER = re.compile(_CURL_USER[:-1] + r"(?![\"'])[^\s:]*:)(\S+)")

_MYSQL = r"(?<![\w-])(?:mysql|mariadb)"
_MYSQL_PASS = r"(" + _MYSQL + r"[\w-]*(?![\w-])" + _to_option(_MYSQL) + r"(?<=\s))(-p)"
MYSQL_PASS_QUOTED = re.compile(_MYSQL_PASS + r"([\"'])((?:\\.|(?!\3)[^\\\r\n])*)\3")
MYSQL_PASS = re.compile(_MYSQL_PASS + r"(?![\"'])(\S+)")

# `<key-ish name> = <value>` in any of the spellings a transcript actually
# carries. Three things this has to get right, each of which it used to get
# wrong and each of which left a real credential standing:
#
#   * THE NAME MAY CONTINUE PAST THE KEYWORD. `\w*` on the LEFT only meant the
#     keyword had to be the last thing before the separator, so `AWS_SECRET_
#     ACCESS_KEY=`, `secret_key:` and `api_key_prod=` all missed. `\w*` on both
#     sides fixes every one of them.
#   * `_key` IS ITS OWN KEYWORD, so `AWS_KEY=` and `LORE_SYNC_HMAC_KEY=` match.
#     Deliberately `_key` and not `key`: the underscore is what makes it a
#     config variable rather than `monkey`, `hotkey` or `keyboard`.
#   * Quoted values are handled first by KV_SECRET_QUOTED. The unquoted
#     matcher must refuse an opening quote: otherwise a first word under
#     eight characters is consumed with its quote and the rest leaks.
KV_SECRET = re.compile(
    r"\b(\w*(?:password|passwd|secret|token|credential|api_key|apikey|_key)\w*)"
    r"([\"']?\s*[=:]\s*)"
    r"(?![\"'])"
    r"(\S{8,})",
    re.IGNORECASE,
)

# The unquoted matcher stops at whitespace. Recheck quoted values as a whole
# so a passphrase does not leave its second and later words in the index.
KV_SECRET_QUOTED = re.compile(
    r"\b(\w*(?:password|passwd|secret|token|credential|api_key|apikey|_key)\w*)"
    r"([\"']?\s*[=:]\s*)([\"'])"
    r"((?:\\.|(?!\3)[^\\])*)\3",
    re.IGNORECASE | re.DOTALL,
)

# Trailing characters a value picked up from the text around it rather than
# from the secret: the closing quote of a JSON string, a comma, a closing
# brace. Stripped before the reference-shape test and handed back after the
# redaction, so `{"password": "..."}` stays a JSON object.
_VALUE_TRAILERS = "\"'`,;)]}>"

# Value shapes that are a POINTER to a secret, not the secret material —
# resolving one back into material needs the vault/keyring/shell it names,
# which this scrubber never has. Redacting the pointer instead of the
# material is its own failure: it destroys the one part of a command that
# was safe to keep. (Observed live: an `op://` reference in a DOXA
# transcript rendered as `[REDACTED:value]`, leaving a command nobody could
# run.) Each pattern anchors the WHOLE captured value (\A...\Z) — a scheme
# prefix is a distinct, well-specified shape, not just a string to strip, so
# a value that only partly looks like one still redacts as material. Kept
# deliberately short: under-redaction leaks a credential, over-redaction
# only mangles a command, and those costs are not symmetric — a shape
# without a citable, standard "this value is a pointer" convention stays
# OUT rather than being guessed at. aws-vault:, gopass: and pass: were all
# considered and left out on that basis: each is primarily an exec-wrapper
# CLI (`aws-vault exec profile -- cmd`, `pass show path`), not an
# established inline value-reference scheme the way op://, vault:// and
# keyring:// are, so anchoring against them would be inventing a shape, not
# citing one.
REFERENCE_SHAPES: list[re.Pattern] = [
    re.compile(r"\Aop://[^\s,=]+\Z"),                       # 1Password CLI reference
    re.compile(r"\Avault(?:://|:)[^\s,=]+\Z", re.IGNORECASE),  # HashiCorp Vault path
    re.compile(r"\Akeyring://[^\s,=]+\Z", re.IGNORECASE),   # OS/credential-keyring reference
    re.compile(r"\A\$\{[A-Za-z_][A-Za-z0-9_]*\}\Z"),       # ${VAR} shell expansion
    re.compile(r"\A\$[A-Za-z_][A-Za-z0-9_]*\Z"),           # $VAR shell expansion
    re.compile(r"\A<[^<>\s]+>\Z"),                          # <placeholder> in example commands
]

# Below this length any `/`-delimited part of a run may stand in a path. A
# longer one has to read like a name (see _is_name). Measured against what each
# side actually looks like: the parts of a path or a URL are words a human typed
# (`storage`, `contents`, `documentstore`), while base64 material has no word
# boundaries in it at all.
_PATH_SEGMENT_MAX = 16

HEX_RUN = re.compile(r"\b[a-fA-F0-9]{40,}\b")
# A standalone run of exactly 32 hex digits: an MD5-shaped digest, and the shape
# of many service API keys. HEX_RUN's floor of 40 let it through. `\b` on both
# sides means a longer run is not touched here (HEX_RUN keeps those) and a
# 32-digit run inside a word (`abc_<32 hex>_def`) is not standalone.
#
# The one exemption is `omp-`: LORE names an oh-my-pi call id it cannot store
# verbatim `omp-` plus the first 32 hex digits of its SHA-256 (tool_actions.rs,
# `omp_call_id`), picked to pass this scrubber. The id is public, derived from a
# hash, and every reader of the index must see it unchanged.
HEX_KEY = re.compile(r"(?<!omp-)\b[a-fA-F0-9]{32}\b")
# The lookbehind no longer excludes `=`. It did, and so `AWS_KEY=<40 chars of
# base64>` -- the single most ordinary way a key appears in a shell line --
# was skipped for being preceded by the very character that introduced it.
# Padding of a preceding run is not a reason to skip: that run consumed its
# own `={0,2}` already.
BASE64_RUN = re.compile(r"(?<![A-Za-z0-9+/])[A-Za-z0-9+/]{40,}={0,2}(?![A-Za-z0-9+/=])")

# `ssh-keygen -lf` prints a public key's fingerprint as "SHA256:" followed by
# the unpadded base64 of the 32-byte SHA-256 digest -- always exactly 43
# characters (ceil(256 / 6)), never padded (ssh-keygen strips the trailing
# `=` a 43-length group would otherwise need). That is a PUBLIC hash of a
# PUBLIC key: printing it lets nobody derive the key it names, the same way
# printing a file's sha256sum is not a leak of the file. It nonetheless falls
# inside BASE64_RUN's alphabet-and-length test, so without an exemption it
# was redacted on every ingest -- and, because the redacted text then never
# matches the disk entry `sync_seed`'s coverage check replays from the log
# (see sync_seed.py), a memory entry holding one never stopped re-seeding.
# The exemption is intentionally narrow: it names the exact prefix AND pins
# the run to the exact digest length, so it can never widen into "any base64
# after a colon" -- a real secret pasted right after literal text "SHA256:"
# still redacts, because it is not 43 characters.
_SSH_FINGERPRINT_PREFIX = "SHA256:"
_SSH_FINGERPRINT_LEN = 43  # base64(sha256(pubkey)), unpadded


def _is_ssh_fingerprint(m: re.Match) -> bool:
    run = m.group(0)
    if len(run) != _SSH_FINGERPRINT_LEN or "=" in run:
        return False
    start = m.start() - len(_SSH_FINGERPRINT_PREFIX)
    return start >= 0 and m.string[start:m.start()] == _SSH_FINGERPRINT_PREFIX


# Every kind name the Rust table carries (scrub_patterns.json) plus the three
# fixed placeholders the key-value, hex and base64 rules write: the
# `[REDACTED:<kind>]` markers this scrubber can have produced itself.
_MARKER_KINDS = frozenset(
    {kind for kind, _ in SECRET_PATTERNS}
    | {"KV_SECRET_QUOTED", "KV_SECRET", "COOKIE_HEADER", "HEADER_SECRET",
       "FLAG_SECRET_QUOTED", "FLAG_SECRET", "CURL_USER_QUOTED", "CURL_USER",
       "MYSQL_PASS_QUOTED", "MYSQL_PASS", "HEX_RUN", "HEX_KEY", "BASE64_RUN",
       "value", "hex", "base64", "cookie"}
)


def _is_replayed_marker(value: str) -> bool:
    """`[REDACTED:<known kind>]` followed only by punctuation a value picks up
    from its surroundings. A note that already went through this scrubber
    comes back through it on every replay; without this guard each pass
    appended one more closing bracket (`[REDACTED:value]]`, then `]]]`).
    """
    if not value.startswith("[REDACTED:"):
        return False
    kind, close, tail = value[len("[REDACTED:"):].partition("]")
    return bool(close) and kind in _MARKER_KINDS and all(c in _VALUE_TRAILERS for c in tail)


def _kv_sub(m: re.Match) -> str:
    key, sep, value = m.group(1), m.group(2), m.group(3)
    # The WHOLE value first: `${MY_TOKEN}` and `<your-key-here>` end in a
    # character `_VALUE_TRAILERS` would otherwise eat, and a pointer with its
    # closing brace removed is no longer a recognisable pointer.
    if any(pat.match(value) for pat in REFERENCE_SHAPES):
        return m.group(0)
    if _is_replayed_marker(value):
        return m.group(0)
    trail = ""
    while value and value[-1] in _VALUE_TRAILERS:
        trail, value = value[-1] + trail, value[:-1]
    if not value or any(pat.match(value) for pat in REFERENCE_SHAPES):
        return m.group(0)
    return f"{key}{sep}[REDACTED:value]{trail}"


def _quoted_kv_sub(m: re.Match) -> str:
    key, sep, quote, value = m.groups()
    if len(value.strip()) < 8 or any(pat.fullmatch(value) for pat in REFERENCE_SHAPES):
        return m.group(0)
    return f"{key}{sep}{quote}[REDACTED:value]{quote}"


def _flag_quoted_sub(m: re.Match) -> str:
    key, sep, quote, value = m.groups()
    # No eight-character floor (see FLAG_SECRET), but an empty value and a
    # pointer are not secrets.
    if not value.strip() or any(pat.fullmatch(value) for pat in REFERENCE_SHAPES):
        return m.group(0)
    return f"{key}{sep}{quote}[REDACTED:value]{quote}"


def _curl_quoted_sub(m: re.Match) -> str:
    key, sep, quote, user, value = m.groups()
    if not value.strip() or any(pat.fullmatch(value) for pat in REFERENCE_SHAPES):
        return m.group(0)
    return f"{key}{sep}{quote}{user}[REDACTED:value]{quote}"


def _cookie_sub(m: re.Match) -> str:
    return f"{m.group(1)}{m.group(2)}[REDACTED:cookie]"


def _base64_sub(m: re.Match) -> str:
    run = m.group(0)
    # An ssh-keygen fingerprint before anything else: it can legitimately
    # contain "+" (checked below as a redact-on-sight signal for everything
    # else), so it has to be excluded before that check runs, not folded
    # into the path carve-outs underneath it.
    if _is_ssh_fingerprint(m):
        return run
    # A long path is a 40+ run over the same alphabet ("/" is base64). Digests
    # are full of them via Bash/Read tool lines and via URLs, and redacting
    # paths would gut the index's main value.
    return run if _is_path(run) else "[REDACTED:base64]"


def _is_path(run: str) -> bool:
    """A path, not a key whose alphabet has the separator.

    "Contains a slash" alone is not path shape: it let
    `abcdefghij/klmnopqrstuvwxyz0123456789ABCDEFGHIJ` through untouched, and an
    AWS secret access key too. The parts of a path and of a URL are WORDS. All
    of them are shorter than 16 characters, or all of them read like names:
    `src/components/onboarding/OrganizationInvitationDialog`."""
    parts = run.split("/")
    return ("+" not in run and "=" not in run and len(parts) > 1
            and (all(len(part) < _PATH_SEGMENT_MAX for part in parts)
                 or all(map(_is_name, parts))))


def _is_name(part: str) -> bool:
    """Words, joined in camel case and with a number at the end at most. Random
    characters mix digits in, change case more often and go longer without a
    vowel. The same rule is `name_like` in rust/lore-core/src/scrub.rs."""
    if len(part) < _PATH_SEGMENT_MAX and part == part.lower():
        return True
    name = part.rstrip("0123456789")
    if len(part) - len(name) > 4 or not name.isalpha():
        return False
    capitals = sum(c.isupper() for c in name)
    if any(len(gap) > 5 for word in re.findall(r"[A-Z]?[a-z]*", name)
           for gap in re.split(r"[aeiouyAEIOUY]", word)):
        return False
    return capitals <= 1 + len(name) // 5 or capitals == len(name) <= 4


def scrub_secrets(text: str) -> str:
    """Credential-shaped substrings replaced with [REDACTED:<kind>].

    Applied per message at both ingestion points (build_digest, index_sessions)
    rather than once at display: a secret that never lands in state.db or a
    worker prompt cannot leak from either, whatever new consumer is added later.
    False positives are accepted by design — a mangled hex string in a digest
    costs a worse review; a replayed credential costs a rotation.
    """
    for kind, pat in SECRET_PATTERNS:
        text = pat.sub(f"[REDACTED:{kind}]", text)
    text = COOKIE_HEADER.sub(_cookie_sub, text)
    text = HEADER_SECRET.sub(_kv_sub, text)
    text = FLAG_SECRET_QUOTED.sub(_flag_quoted_sub, text)
    text = FLAG_SECRET.sub(_kv_sub, text)
    text = CURL_USER_QUOTED.sub(_curl_quoted_sub, text)
    text = CURL_USER.sub(_kv_sub, text)
    text = MYSQL_PASS_QUOTED.sub(_flag_quoted_sub, text)
    text = MYSQL_PASS.sub(_kv_sub, text)
    text = KV_SECRET_QUOTED.sub(_quoted_kv_sub, text)
    text = KV_SECRET.sub(_kv_sub, text)
    text = HEX_RUN.sub("[REDACTED:hex]", text)
    text = HEX_KEY.sub("[REDACTED:hex]", text)
    return BASE64_RUN.sub(_base64_sub, text)
