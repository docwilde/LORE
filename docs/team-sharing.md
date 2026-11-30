# Team push and search pilot

LORE can publish reviewed project knowledge to a project-bound lore-hub account.
Each client pulls that feed into a separate local SQLite and FTS5 index under
`LORE_ROOT/team/`. Personal sync keeps its own account, signing key, and cursor.

## Configure a disposable team

Create a separate account on a hub with team support. Mint a distinct credential
for each participant. A publisher needs `push`. A reader needs `pull`.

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

Prepare a JSON file with the exact shareable text. Use new UUIDs for the team
records. A belief's evidence refers to session summary UUIDs included in the
same batch. A skill's name and body describe an exact revision.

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
text itself for sensitive material. This pilot reads only the chosen draft.
It leaves personal beliefs, installed skills and transcripts in the local store.

## Pull and search

```sh
lore team pull
lore team search "smoke suite"
```

Pull processes one page atomically. Repeat while the result reports
`"more": true`. Search identifies the team project and the publishing
credential's machine label. Team skills are searchable records and stay
inactive. Repeating a publish with the same IDs, content and publisher is
idempotent. Use a new ID for a new revision while the pilot uses immutable
records.

The pilot covers a single project per team account, reviewed local drafts,
and manual publish and pull. Retractions, publishing directly from stored
beliefs or sessions, skill activation controls, and remote deployment
acceptance are follow-on work.
