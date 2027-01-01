# Releasing 1.1 (elbow arrows)

**This release can't be undone by redeploying the old version.** It stores boards in snapshot
format 4. The old server reads format 3 and answers `load failed` for any board the new one has
written. The only way back is to restore a copy of the database, which loses every edit made
since the copy. **Prefer fixing forward.**

Production is one Fly machine with SQLite at `/data/xtt.db` on the `xtt_data` volume
([ADR 0014](arch/0014-one-fly-machine-with-sqlite-volume.md)). Treat its boards as ones to keep.

The copy holds private account data (users, sessions, sealed TOTP secrets, every board). Keep it
out of the repo, off shared drives, and delete it when you no longer need it.

**The new arrowheads are one-way too.** Releases with the shape library add triangle, diamond,
circle, bar and crow's-foot heads. There is no format change, but they are written to the op log
and to format 4 snapshots, which an older server (1.1 included) can't read. Once anyone has
used one, the deploy can't be rolled back: fix forward, or restore a copy taken before it.

## Releasing 2.3 (arrow labels and new heads)

1. Copy the database first, as in steps 1 and 2 below (name it `xtt-pre-2.3.db`).
2. Deploy as in step 3. The protocol version rises (to 6 with all of phase 2), so tabs left
   open get the "new version" reload notice. The snapshot format stays 4.
3. Check `/healthz`, then on a throwaway board label an arrow, give it a filled diamond, and
   reload.
4. Once anyone has used a new head, the previous server can't open that board, so **fix
   forward**. Restoring the copy (step 5) loses every edit made since it was taken.

## 1. Copy the database

The server keeps running, and no deploy is needed for this.

```sh
fly ssh console -C "sh -c 'df -h /data; du -h /data/xtt.db*'"
```

Free space should be at least three times the size of `xtt.db` and `xtt.db-wal` together (the
copy, a restored database, and room to run). Then, in a shell on the machine:

```sh
fly ssh console
apt-get update && apt-get install -y sqlite3     # gone again after the next deploy
sqlite3 /data/xtt.db ".timeout 5000" ".backup /data/xtt-pre-1.1.db"
sqlite3 /data/xtt-pre-1.1.db "PRAGMA integrity_check;"      # must print: ok
exit
```

Use `.backup`, not `cp`: recent writes are in `xtt.db-wal`. If it doesn't finish because the
server keeps writing, run it again at a quiet time.

## 2. Check the copy opens, and download it

```sh
mkdir -p ~/xtt-backups && chmod 700 ~/xtt-backups
fly ssh sftp get /data/xtt-pre-1.1.db ~/xtt-backups/xtt-pre-1.1.db
chmod 600 ~/xtt-backups/xtt-pre-1.1.db
sqlite3 ~/xtt-backups/xtt-pre-1.1.db "PRAGMA integrity_check; SELECT count(*) FROM boards;"
```

## 3. Deploy

Note the image that is running now; restoring needs it.

```sh
fly image show
fly releases --image
```

Then, from a clean checkout of `main`:

```sh
fly deploy
```

Tabs left open across the deploy are told to reload.

## 4. Check after deploying

1. `curl -fsS https://xtt.me/healthz`
2. Sign in. Open an existing board: its arrows are unchanged and still straight.
3. On a new throwaway board, draw an elbow arrow between two shapes. It has only horizontal and
   vertical segments, and is still there after a reload.

## 5. If something is wrong

Fix forward where you can: a fix deployed on top keeps everyone's edits.

### Restore the copy (loses every edit made since it was taken)

The server must not be running while its database is replaced. Start the machine on a command
that does nothing, which takes the site down:

```sh
fly machine list
fly machine update <machine-id> --command "sleep infinity" --skip-health-checks --yes
fly ssh console
```

On the machine, move the database **and its `-wal` and `-shm` files** aside (a leftover WAL
would be applied to the restored file), then put the copy in place:

```sh
mkdir /data/broken
mv /data/xtt.db* /data/broken/
cp /data/xtt-pre-1.1.db /data/xtt.db
apt-get update && apt-get install -y sqlite3
sqlite3 /data/xtt.db "PRAGMA integrity_check;"              # must print: ok
exit
```

If the copy on the volume is gone, upload yours first with
`fly ssh sftp put ~/xtt-backups/xtt-pre-1.1.db /data/xtt-pre-1.1.db`.

Then start the previous image from step 3:

```sh
fly deploy --image <previous image reference>
curl -fsS https://xtt.me/healthz
```

If `/healthz` doesn't answer, check that the machine isn't still set to `sleep infinity`
(`fly machine status <machine-id> --display-config`). Then open an old board. `/data/broken`
holds the edits that were lost; delete it once you're sure you don't need them.

## 6. Clean up

Once the checks in step 4 pass:

```sh
fly ssh console -C "rm /data/xtt-pre-1.1.db"
```

Keep the copy on your computer for as long as you might want it, then delete it.

## What has been rehearsed

Steps 1 and 5 were run locally against a database a server was writing to, with the previous
version (`a7af4cf`) and this one: the copy passed `integrity_check`, both versions exported the
copied boards unchanged, the previous version failed on a board the new one had written, and
opened the restored boards. The `fly` commands have **not** been run.

# Tracking

xtt.me sends page views and events to Umami at `stats.corkill.io` when the image is built with
`PUBLIC_UMAMI_WEBSITE_ID`, set in `fly.toml` under `[build.args]`. Without that line the pages
have no tracker and nothing is sent.

## Turning it off

1. Delete the `PUBLIC_UMAMI_WEBSITE_ID` line from `fly.toml` and commit that to `main`.
2. Deploy current `main` from a clean checkout with `fly deploy`. **Don't deploy an older image
   to get rid of the tracker:** an older server can't open boards that use newer features (see
   above).
3. `curl -fsS https://xtt.me/login | grep -c umami-tracker` should print `0`.

Tabs opened before the deploy keep the tracker until they are reloaded.

## After each Umami upgrade

`c.js` loads live from `stats.corkill.io`, so an upgrade changes what xtt.me runs without a
deploy, and could stop calling the function that removes board ids and invite tokens. Run the
live tracker test after every upgrade. From the repo root:

```sh
PUBLIC_UMAMI_WEBSITE_ID=00000000-0000-0000-0000-000000000000 make web-release
cargo build -p xtt-server
cd tests/e2e
npm ci && npx playwright install chromium
XTT_UMAMI_LIVE=1 npx playwright test umami-live --project=webgpu --project=webgl2
```

It serves your local build as `https://xtt.me` and downloads the real `c.js`; it answers
`/api/c` itself, so nothing is recorded in Umami and production is never contacted. All four
tests should pass. `web/` keeps the dummy id until you build again.

If a message holds an id or token, or arrives when Do Not Track is on, turn tracking off.
A failure that says `c.js answered 403` means the stats server challenged the test and nothing
was checked: wait a few minutes and run it again.
