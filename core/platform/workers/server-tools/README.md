# Server tools (`worker-server-tools`)

The only program of the platform that may speak to Docker. Tech's pages Backups, Containers, Commands, Data clone, App downloads and
Server activity work through it; it has no web page, no port and no host, and sits on an internal network (`server-tools`) with Tech alone.

- Every request needs `Authorization: Bearer <SERVER_TOOLS_TOKEN>` and `x-internal-actor`, the address of the admin Tech has checked.
- What may be touched comes from the environment on the server, never from a request: the compose project, the services that run
  MongoDB, the staging database. A container of another project is not shown and cannot be handled.
- No shell runs what somebody typed. Commands are a fixed list (`commands.rs`), and every program gets its arguments one by one.
- Every action is written to `audit.jsonl` when it is asked and when it has ended, with who and why. The file is outside every
  database, so a restore cannot change it.
- One backup, restore, copy or build of apps at a time. Logs and answers go through `redact.rs`, which hides passwords, tokens and keys.

## How it works

| | |
| --- | --- |
| Backup | `mongodump --archive --gzip` inside the database's own container, streamed into `STORE_DIR`; its SHA-256 and what it holds are kept beside it. Refused when `SPARE_MB` would not stay free. |
| Restore | Chosen databases only. Checks the file, makes a backup of how things are, stops the portals of those databases, puts the data back and starts them again, also when it fails. |
| Upload | A file from another server, in pieces; looked into before it is kept. |
| Copy to staging | Drops and fills the staging database with names, addresses, numbers and secrets made unreadable (`mask.js`). Needs `STAGING_DATABASE` and the label `dashapp.role=staging-database` on that container. |
| Containers | List with use, log, start, stop, restart. The databases, `GUARDED` and this worker cannot be stopped. |
| App downloads | The files of every app in `apps.rs`, `INSTALLERS_DIR/<app>/<version>/`. Android apps are built here, one after the other, in a container of the [app builder](../../app-builder/README.md) with a limit on memory and processor; it sees the folder of its own build and two volumes, nothing else. A build does not start without `BUILDER_MEMORY_MB` to spare, can be stopped, and leaves `build.json` and `build.log` beside the APK (a failed one its log in `<app>/.build`). Removes the files of old versions and leaves a note of when. |

## Settings (`platform/server-tools.env`, written by deploy.sh)

| Name | Default | |
| --- | --- | --- |
| `SERVER_TOOLS_TOKEN` | (needed) | at least 24 characters; Tech gets the same one |
| `PROJECT` | `dashapp` | the compose project |
| `DATABASES` | `platform-mongo` | services that run MongoDB, the main one first |
| `STAGING_DATABASE` | (none) | `<compose project>/<service>`; without it nothing can be copied |
| `GUARDED` | `rabbitmq,portal-tech,portal` | services that can be restarted but not stopped |
| `STORE_DIR` | `/backups` | backups, jobs and the audit log (`/srv/dashapp-backups` on the server) |
| `INSTALLERS_DIR` | `/builds` | `<app>/<version>/`; the desktop Time Tracker's workflow fills `tracker` |
| `INSTALLERS_HOST_DIR` | `/srv/dashapp-builds` | the same folder as the server names it |
| `APP_BUILDER_IMAGE` | (none; compose sets it) | without it no app is built; fetched when a build is asked for |
| `BUILDER_MEMORY_MB` | 5120 | the most a build may use |
| `BUILDER_ROOM_MB` | 8192 | room on the disk a build needs, besides `SPARE_MB` |
| `SPARE_MB` | 2048 | room that must stay free |

Backups stay on the same server: a lost disk takes them along, so download one now and then.

## Build and test

```sh
cargo test -p worker-server-tools          # from core/platform; the test with real containers needs Docker and a mongo:8 image
docker build -f workers/server-tools/Dockerfile -t dashapp-worker-server-tools .
```
