# CI

Scripts behind `.github/workflows/dashapp-deploy.yml` and `certificates.yml`. No packages to install; tests: `node --test "core/ci/test/*.test.mjs"`.

| Script | Does |
| --- | --- |
| `affected.mjs` | Compares the commit with the newest one in its history that passed completely and plans what to test and which images to build. A change in one portal runs that portal only; the engine, the shared UI, the catalogue and the lock files reach every portal; a change of the pipeline tests everything. Portals with a new image are also opened in a browser (`core/platform/e2e`), on up to 4 runners. |
| `reuse-images.sh` | Gives the images of the passed commit the new tag, so nothing unchanged is built again. What Docker Hub refuses for a moment is asked again. |
| `duplication.mjs` | Duplicate code gate (jscpd): an area may keep the duplicated lines it has, never gain any. `--update` after removing some. |
| `security.mjs` | Known vulnerabilities in every lock file (npm audit, cargo audit) and secrets in the git history (gitleaks). High and critical ones fail; `security-accepted.json` lists the ones somebody accepted, with a reason and an end date. |
| `rust-coverage.mjs` | Coverage per Rust crate, without its tests. `rust-coverage-floor.json` holds the value below which a crate may not fall; raise it when it rises. The web apps must be at 100% (`core/platform/scripts/coverage.mjs`). |
| `sonar.mjs` | Result of the SonarQube scan (advisory). |
| `report.mjs` | Writes the one short comment on the pull request. What a run did not test keeps its last result. |
| `ai-cost.mjs` | Adds AI tokens and cost to that comment. Run it on your machine after a push (`node core/ci/ai-cost.mjs`): it measures the Claude Code transcripts there. |
| `mac-again.mjs` | Starts a job again that GitHub cancelled because no Mac was free within 15 minutes; only the newest run of a workflow and branch, at most 8 times. |
| `certificates.sh` | Days left on every public certificate; with 5 or fewer the workflow has the server renew. |

A merge of a commit that passed on `staging` into `main` changes no file compared with it, so that run reuses every image and goes straight to the deployment.
