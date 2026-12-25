# Builds organization portal images (suryanshbusiness/dashapp-portal-<id>), and with `bake workers` the images of the
# platform's workers (core/platform/workers/<id>: suryanshbusiness/dashapp-worker-<id>).
#   docker buildx bake -f core/platform/docker-bake.hcl                          everything inside Docker
#   PORTALS='["crm"]' DOCKERFILE=Dockerfile.ci docker buildx bake ... --push     only some, from files in out/ (CI)
# TAG is the commit (set by the workflow).
variable "TAG" { default = "latest" }
variable "REPO" { default = "suryanshbusiness/dashapp-portal" }
variable "DOCKERFILE" { default = "Dockerfile" }
variable "PORTALS" {
  default = "[\"admin\", \"analytics\", \"logs\", \"ai\", \"crm\", \"marketing\", \"website\", \"communications\", \"finance\", \"legal\", \"support\", \"tech\", \"developers\", \"employee\", \"hr\", \"integrations\", \"client\", \"ecomm\", \"uploads\", \"workflows\", \"agents\", \"intel\", \"localization\", \"mcp\", \"tests\", \"tracker\", \"bookings\", \"realstate\", \"laundry\", \"pos\", \"salon\", \"customers\", \"dine\", \"fleet\", \"inventory\", \"mobile\"]"
}

variable "WORKER_REPO" { default = "suryanshbusiness/dashapp-worker" }
variable "WORKERS" { default = "[\"reel-render\", \"server-tools\"]" }

group "default" { targets = ["portal"] }
group "workers" { targets = ["worker"] }

target "portal" {
  name       = "portal-${id}"
  matrix     = { id = jsondecode(PORTALS) }
  context    = "."
  dockerfile = DOCKERFILE
  args       = { PORTAL = id }
  tags       = ["${REPO}-${id}:${TAG}"]
}

target "worker" {
  name       = "worker-${id}"
  matrix     = { id = jsondecode(WORKERS) }
  context    = "."
  dockerfile = "workers/${id}/${DOCKERFILE}"
  tags       = ["${WORKER_REPO}-${id}:${TAG}"]
}
