#!/usr/bin/env bash
# Writes the fastlane lanes of .github/workflows/mobile-app.yml. They read work.json and the keys in $OUT.
set -euo pipefail
mkdir -p fastlane
cat > fastlane/Fastfile <<'RUBY'
require "json"
OUT = ENV.fetch("OUT")
WORK = JSON.parse(File.read(File.join(OUT, "work.json")))
APP_ROOT = File.expand_path("..", __dir__)
opt_out_usage

def everyone?
  WORK["track"] == "production"
end

platform :android do
  # What Google Play is told in every lane: only the release changes, never the listing.
  def play(more)
    upload_to_play_store({
      package_name: WORK["id"], json_key: File.join(OUT, "keys/play.json"), track: everyone? ? "production" : "internal",
      skip_upload_apk: true, skip_upload_metadata: true, skip_upload_images: true, skip_upload_screenshots: true
    }.merge(more))
  end

  def part
    WORK["percent"].to_f / 100
  end

  lane :send do
    note = WORK["note"].to_s.strip
    unless note.empty?
      folder = File.join(OUT, "metadata/en-US/changelogs")
      FileUtils.mkdir_p(folder)
      File.write(File.join(folder, "default.txt"), note)
    end
    staged = everyone? && part < 1
    play({
      aab: File.join(OUT, "app.aab"), metadata_path: File.join(OUT, "metadata"), skip_upload_changelogs: note.empty?,
      release_status: staged ? "inProgress" : "completed", rollout: staged ? part.to_s : nil
    }.compact)
  end

  lane :percent do
    play({
      version_code: WORK["number"].to_i, skip_upload_aab: true, skip_upload_changelogs: true,
      release_status: part < 1 ? "inProgress" : "completed", rollout: part < 1 ? part.to_s : "1.0"
    })
  end

  lane :halt do
    play({
      version_code: WORK["number"].to_i, skip_upload_aab: true, skip_upload_changelogs: true, release_status: "halted", rollout: part.to_s
    })
  end
end

platform :ios do
  def key
    app_store_connect_api_key(
      key_id: ENV.fetch("ASC_API_KEY_ID"), issuer_id: ENV.fetch("ASC_API_ISSUER_ID"), key_filepath: File.join(OUT, "keys/asc.p8")
    )
  end

  lane :build do
    setup_ci
    id = WORK["id"]
    team = ENV["APPLE_TEAM_ID"].to_s
    match({ type: "appstore", readonly: true, app_identifier: id, api_key: key, team_id: team.empty? ? nil : team }.compact)
    profile = lane_context[SharedValues::MATCH_PROVISIONING_PROFILE_MAPPING].fetch(id)
    set = {
      "PRODUCT_BUNDLE_IDENTIFIER" => id, "MARKETING_VERSION" => ENV.fetch("APP_VERSION_NAME"), "CURRENT_PROJECT_VERSION" => ENV.fetch("APP_BUILD_NUMBER"),
      "APP_NAME" => ENV.fetch("APP_NAME"), "APP_KIND" => ENV.fetch("APP_KIND"), "APP_ORG" => ENV.fetch("APP_ORG"), "APP_CODE" => ENV.fetch("APP_CODE"),
      "APP_COLOR" => ENV.fetch("APP_COLOR").delete("#"), "CODE_SIGN_STYLE" => "Manual", "CODE_SIGN_IDENTITY" => "Apple Distribution",
      "PROVISIONING_PROFILE_SPECIFIER" => profile
    }
    set["APP_SCHEME"] = ENV.fetch("APP_SCHEME")
    host = ENV.fetch("APP_LINK_HOST")
    # Only an app with an address for links needs Apple's "Associated Domains", which its profile must have then.
    set.merge!("APP_LINK_HOST" => host, "CODE_SIGN_ENTITLEMENTS" => "Configuration/Links.entitlements") unless host.empty?
    set["DEVELOPMENT_TEAM"] = team unless team.empty?
    build_app(
      project: File.join(APP_ROOT, "iosApp/iosApp.xcodeproj"), scheme: "iosApp", configuration: "Release", export_method: "app-store",
      output_directory: OUT, output_name: "app.ipa", xcargs: set.map { |k, v| "#{k}=#{v.shellescape}" }.join(" "),
      export_options: { provisioningProfiles: { id => profile } }
    )
  end

  lane :send do
    ipa = File.join(OUT, "app.ipa")
    note = WORK["note"].to_s.strip
    if everyone?
      upload_to_app_store(
        api_key: key, ipa: ipa, app_identifier: WORK["id"], app_version: WORK["version"], submit_for_review: true, automatic_release: true, force: true,
        release_notes: { "default" => note.empty? ? "Small improvements." : note }, skip_screenshots: true, precheck_include_in_app_purchases: false
      )
    else
      upload_to_testflight(api_key: key, ipa: ipa, app_identifier: WORK["id"], skip_waiting_for_build_processing: true)
    end
  end
end
RUBY
