# Sharing project knowledge with a team

LORE can publish reviewed project knowledge to a project-bound lore-hub account.
Each client pulls that feed into a separate local SQLite and FTS5 index under
`LORE_ROOT/team/`. Personal sync keeps its own account, signing key, and cursor.

## Configure a disposable team

Create a separate team account on lore-hub 0.4.0 or later. Mint a distinct
credential for each participant. A publisher needs `push`. A reader needs `pull`.

```sh
lore-hub token new --account widget-team --team-project github.com/example/widget \
  --machine alice --scopes push,pull
lore-hub token new --account widget-team --team-project github.com/example/widget \
  --machine bob --scopes pull
```

Set `LORE_TEAM_URL`, `LORE_TEAM_ACCOUNT`, and `LORE_TEAM_TOKEN` for the selected
team in the client environment. Keep the bearer token private. Use HTTPS for a
remote hub. Plain HTTP is available on loopback IPs for isolated testing. Run the
client commands from a checkout whose Git origin resolves to the account's
project key. Existing personal accounts keep their original scope.

## Review and publish

Use `lore team draft` to select stored records. Supply a title and summary
for each session. Optionally include up to eight specific user or assistant
messages using zero-based offsets from `lore session` without a grep filter.
List active project belief IDs from `lore belief list --subject project` and
exact installed skill directory names.
Each selected belief must cite at least one of the selected sessions in
LORE's project evidence. The resulting draft carries fresh share IDs and
omits local session IDs, paths, and evidence notes.

```json
{
  "sessions": [{
    "session_id": "indexed-session-id",
    "title": "Smoke test",
    "summary": "The smoke suite passed after the configuration fix.",
    "messages": [2]
  }],
  "beliefs": [42],
  "skills": ["smoke-tests"]
}
```

```sh
lore team draft selection.json > share.json
```

You can also prepare a batch by hand with the exact shareable text and new
UUIDs. A belief's evidence refers to session summary UUIDs included in that
batch. A skill's name and body describe an exact revision.

```json
{
  "version": 1,
  "project_key": "github.com/example/widget",
  "records": [
    {
      "id": "e61c2083-213a-41a3-b314-b95c7e9817d5",
      "kind": "session",
      "title": "Smoke test",
      "summary": "The smoke suite passed after the configuration fix."
    },
    {
      "id": "60bd8075-42fa-4887-a675-f08d552a7bd9",
      "kind": "belief",
      "claim": "The smoke suite covers configuration startup.",
      "evidence": ["e61c2083-213a-41a3-b314-b95c7e9817d5"]
    },
    {
      "id": "255821a2-70bc-4c0e-a0c4-97fe9cd6c4d8",
      "kind": "skill",
      "name": "smoke-tests",
      "body": "Run the smoke suite after changing startup configuration."
    }
  ]
}
```

```sh
lore team preview share.json
lore team publish share.json
```

Preview is local. Publish checks the hub account and project, shows the exact
batch and destination, and asks for its digest in the terminal before sending
the reviewed bytes. The client refuses extra metadata, missing evidence,
recognizable home paths and text flagged by its secret scrubber. Review the
text itself for sensitive material. Draft generation reads the selected
records locally and publishes only after a separate terminal review.

## Pull and search

```sh
lore team pull
lore team search "smoke suite"
```

Pull processes one page atomically. Repeat while the result reports
`"more": true`. Search identifies the team project and the publishing
credential's machine label. Repeating a publish with the same IDs, content
and publisher is idempotent. Save and reuse the draft when retrying.

## Activate and withdraw records

Pulled skill revisions are inactive initially. Find the UUID with `lore team
search`, then review and activate the exact revision in the terminal. An
active revision is available through `lore team skill read` in this team's
project. Activation lives in the team index and requires no installation
into a global skill directory.

```sh
lore team skill activate <skill-id>
lore team skill read <skill-id>
lore team skill deactivate <skill-id>
lore team retract <record-id>
```

Retraction requires push scope and the original publishing machine. If a
session summary is withdrawn, the hub also withdraws beliefs that cite it.
After a subscriber pulls the retractions, the affected records disappear
from search and any active skill revision is removed. Retractions apply to
the feed and synced team indexes. Recipients may have saved copies elsewhere.
Use a new UUID to publish a new revision.
