//! More map providers: MapTiler, HERE and TomTom. Each draws raster tiles in the same Leaflet view as OpenStreetMap,
//! with the provider's required credit line. The map key reaches the browser, so restrict it to your domains in the
//! provider's console. Google Maps, Leaflet and Mapbox live in `adapters.rs`.

use crate::http::{Ctx, json_or_error};
use crate::lookups::read;
use crate::oauth::value_str;
use crate::store::Conn;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};

pub fn supported(id: &str) -> bool {
    matches!(id, "maptiler" | "here" | "tomtom")
}

fn style(conn: &Conn, default: &str) -> String {
    let s = conn.cfg("style");
    if s.is_empty() { default.to_owned() } else { s }
}

/// Everything but RFC 3986 unreserved characters, so style names like streets-v4 stay readable.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

fn enc(s: &str) -> String {
    utf8_percent_encode(s, UNRESERVED).to_string()
}

/// The Leaflet tile template and credit line for a provider, or None for providers drawn elsewhere.
pub fn tiles(id: &str, key: &str, style: &str, year: &str) -> Option<(String, String)> {
    let (key, style) = (enc(key), enc(style));
    Some(match id {
        "maptiler" => (
            format!("https://api.maptiler.com/maps/{style}/256/{{z}}/{{x}}/{{y}}.png?key={key}"),
            "© MapTiler © OpenStreetMap contributors".to_owned(),
        ),
        "here" => (
            format!(
                "https://maps.hereapi.com/v3/base/mc/{{z}}/{{x}}/{{y}}/png?size=256&style={style}&apiKey={key}"
            ),
            format!("© {year} HERE"),
        ),
        "tomtom" => (
            format!(
                "https://api.tomtom.com/maps/orbis/display/raster/tile/{{z}}/{{x}}/{{y}}?apiVersion=2&key={key}&style={style}&tileSize=256"
            ),
            "© TomTom © OpenStreetMap contributors".to_owned(),
        ),
        _ => return None,
    })
}

fn default_style(id: &str) -> &'static str {
    match id {
        "here" => "explore.day",
        "tomtom" => "street-light",
        _ => "streets-v4",
    }
}

/// What the browser needs to draw the map.
pub fn browser_config(conn: &Conn) -> Option<Value> {
    let id = conn.provider.id.as_str();
    let year: String = mongodb::bson::DateTime::now()
        .try_to_rfc3339_string()
        .unwrap_or_default()
        .chars()
        .take(4)
        .collect();
    let (url, credit) = tiles(
        id,
        &conn.cfg("api_key"),
        &style(conn, default_style(id)),
        &year,
    )?;
    Some(json!({ "kind": "leaflet", "tileUrl": url, "attribution": credit }))
}

/// Geocode one well-known place with the key: proof that it works for this server.
pub async fn test(ctx: &Ctx, conn: &mut Conn) -> Result<String, String> {
    let key = conn.cfg("api_key");
    let id = conn.provider.id.as_str();
    let (who, req) = match id {
        "maptiler" => (
            "MapTiler",
            ctx.http
                .get(ctx.url("https://api.maptiler.com/geocoding/New%20Delhi.json"))
                .query(&[("key", key.as_str()), ("limit", "1")]),
        ),
        "here" => (
            "HERE",
            ctx.http
                .get(ctx.url("https://geocode.search.hereapi.com/v1/geocode"))
                .query(&[("q", "New Delhi"), ("limit", "1"), ("apiKey", key.as_str())]),
        ),
        "tomtom" => (
            "TomTom",
            ctx.http
                .get(ctx.url("https://api.tomtom.com/maps/orbis/places/geocode"))
                .query(&[("query", "New Delhi"), ("maxResults", "1")])
                .header("TomTom-Api-Key", key.as_str())
                .header("TomTom-Api-Version", "2"),
        ),
        other => return Err(format!("{other} is not a map provider here.")),
    };
    let body = json_or_error(
        req.header("Referer", "https://integrations.dashapp.cloud/")
            .send()
            .await
            .map_err(|e| e.to_string())?,
    )
    .await
    .map_err(|e| {
        if e.starts_with("401") || e.starts_with("403") {
            format!(
                "{who} refused the key ({e}). Check it is active and that its allowed domains include \
                 *.dashapp.cloud."
            )
        } else {
            format!("{who}: {e}")
        }
    })?;
    let place = [
        &body["features"][0]["place_name"],
        &body["items"][0]["title"],
        &body["results"][0]["address"]["freeformAddress"],
        &body["features"][0]["properties"]["address"]["formattedAddress"],
    ]
    .into_iter()
    .map(value_str)
    .find(|s| !s.is_empty());
    conn.account.insert("name".into(), json!(who));
    Ok(match place {
        Some(p) => format!("The key works: address search found {p}."),
        None => "The key works.".to_owned(),
    })
}

/// The most places one question measures to: one Mapbox request holds 25 points, and Google bills each one.
pub const MOST_PLACES: usize = 24;

fn point(v: &Value) -> Result<(f64, f64), String> {
    let (lat, lng) = (v["lat"].as_f64(), v["lng"].as_f64());
    match (lat, lng) {
        (Some(lat), Some(lng)) if lat.abs() <= 90.0 && lng.abs() <= 180.0 => Ok((lat, lng)),
        _ => Err("Give every place as { lat, lng }.".into()),
    }
}

/// `maps.distance`: how far it is by road, by car and without traffic, from one place to others. The answer is in the
/// order asked, with null where no road leads.
pub async fn distance(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let from = point(&args["from"])?;
    let to = args["to"].as_array().into_iter().flatten().map(point);
    let to = to.collect::<Result<Vec<_>, _>>()?;
    if to.is_empty() || to.len() > MOST_PLACES {
        return Err(format!("Ask for 1 to {MOST_PLACES} places at once."));
    }
    let who = conn.provider.name.as_str();
    let mut items = vec![Value::Null; to.len()];
    match conn.provider.id.as_str() {
        "google-maps" => {
            let key = conn.secret("server_api_key");
            if key.is_empty() {
                return Err("Road distances need the server key of the Google Maps connection, allowed to use the Routes API.".into());
            }
            let at = |(lat, lng): (f64, f64)| json!({ "waypoint": { "location": { "latLng": { "latitude": lat, "longitude": lng } } } });
            let places: Vec<Value> = to.into_iter().map(at).collect();
            let url = "https://routes.googleapis.com/distanceMatrix/v2:computeRouteMatrix";
            let req = ctx
                .http
                .post(ctx.url(url))
                .header("X-Goog-Api-Key", key)
                .header(
                    "X-Goog-FieldMask",
                    "originIndex,destinationIndex,distanceMeters,duration,condition",
                )
                .json(&json!({ "origins": [at(from)], "destinations": places, "travelMode": "DRIVE" }));
            let v = read(who, req).await.map_err(|f| f.message)?;
            for e in v.as_array().into_iter().flatten() {
                // Google leaves out what is zero.
                let nth = e["destinationIndex"].as_u64().unwrap_or(0) as usize;
                let seconds = e["duration"].as_str().and_then(|s| s.strip_suffix('s'));
                let seconds = seconds.and_then(|s| s.parse::<f64>().ok());
                if e["condition"] == "ROUTE_EXISTS"
                    && let Some(item) = items.get_mut(nth)
                {
                    let meters = e["distanceMeters"].as_f64().unwrap_or(0.0);
                    *item = json!({ "meters": meters, "seconds": seconds });
                }
            }
        }
        "mapbox" => {
            let points = std::iter::once(from).chain(to);
            let points: Vec<String> = points.map(|(lat, lng)| format!("{lng},{lat}")).collect();
            let url = format!(
                "https://api.mapbox.com/directions-matrix/v1/mapbox/driving/{}",
                points.join(";")
            );
            let req = ctx
                .http
                .get(ctx.url(&url))
                .query(&[
                    ("sources", "0"),
                    ("annotations", "distance,duration"),
                    ("access_token", conn.cfg("public_token").as_str()),
                ])
                .header("Referer", "https://integrations.dashapp.cloud/");
            let v = read(who, req).await.map_err(|f| f.message)?;
            for (n, item) in items.iter_mut().enumerate() {
                // The first point is the start itself.
                if let Some(meters) = v["distances"][0][n + 1].as_f64() {
                    *item = json!({ "meters": meters, "seconds": v["durations"][0][n + 1] });
                }
            }
        }
        _ => {
            return Err(format!(
                "{who} does not measure roads here: use Google Maps or Mapbox."
            ));
        }
    }
    Ok(json!({ "items": items, "provider": who }))
}

/// The most places one address answers with.
pub const MOST_FOUND: usize = 5;

/// `maps.geocode`: the places a typed address may mean, the likeliest first.
pub async fn geocode(ctx: &Ctx, conn: &Conn, args: &Value) -> Result<Value, String> {
    let address = args["address"].as_str().unwrap_or_default().trim();
    if address.chars().count() < 3 || address.chars().count() > 300 {
        return Err("Give an address of 3 to 300 characters.".into());
    }
    let who = conn.provider.name.as_str();
    let (key, most) = (conn.cfg("api_key"), MOST_FOUND.to_string());
    let get = |url: &str| ctx.http.get(ctx.url(url));
    let req = match conn.provider.id.as_str() {
        "google-maps" => {
            let key = conn.secret("server_api_key");
            if key.is_empty() {
                return Err("Finding an address needs the server key of the Google Maps connection, allowed to use the Geocoding API.".into());
            }
            get("https://maps.googleapis.com/maps/api/geocode/json")
                .query(&[("address", address), ("key", key.as_str())])
        }
        "leaflet" => {
            let base = conn.cfg("geocoder_url");
            get(&format!("{}/search", base.trim_end_matches('/'))).query(&[
                ("q", address),
                ("format", "jsonv2"),
                ("limit", &most),
            ])
        }
        "mapbox" => {
            let token = conn.cfg("public_token");
            get("https://api.mapbox.com/search/geocode/v6/forward").query(&[
                ("q", address),
                ("limit", &most),
                ("access_token", &token),
            ])
        }
        "maptiler" => get(&format!(
            "https://api.maptiler.com/geocoding/{}.json",
            enc(address)
        ))
        .query(&[("key", key.as_str()), ("limit", &most)]),
        "here" => get("https://geocode.search.hereapi.com/v1/geocode").query(&[
            ("q", address),
            ("limit", &most),
            ("apiKey", &key),
        ]),
        "tomtom" => get("https://api.tomtom.com/maps/orbis/places/geocode")
            .query(&[("query", address), ("maxResults", &most)])
            .header("TomTom-Api-Key", key.as_str())
            .header("TomTom-Api-Version", "2"),
        _ => return Err(format!("{who} does not find addresses here.")),
    };
    let req = req.header("Referer", "https://integrations.dashapp.cloud/");
    let v = read(who, req).await.map_err(|f| f.message)?;
    if let Some(s @ ("REQUEST_DENIED" | "OVER_QUERY_LIMIT" | "INVALID_REQUEST")) =
        v["status"].as_str()
    {
        return Err(format!("{who}: {s} {}", value_str(&v["error_message"])));
    }
    let list = [&v, &v["results"], &v["items"], &v["features"]]
        .into_iter()
        .find_map(Value::as_array);
    let items: Vec<Value> = list.into_iter().flatten().filter_map(found).collect();
    let items = &items[..items.len().min(MOST_FOUND)];
    Ok(json!({ "items": items, "provider": who }))
}

/// One place of an answer, whichever provider's shape it has; None without a name or a point.
fn found(v: &Value) -> Option<Value> {
    let props = &v["properties"];
    let name = [
        &v["formatted_address"],
        &v["display_name"],
        &v["place_name"],
        &props["full_address"],
        &props["address"]["formattedAddress"],
        &v["address"]["label"],
        &v["title"],
        &props["name"],
    ]
    .into_iter()
    .find_map(Value::as_str)?;
    // Nominatim writes its numbers as text.
    let number = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
    let pairs = [
        (
            &v["geometry"]["location"]["lat"],
            &v["geometry"]["location"]["lng"],
        ),
        (&v["position"]["lat"], &v["position"]["lng"]),
        (
            &v["geometry"]["coordinates"][1],
            &v["geometry"]["coordinates"][0],
        ),
        (&v["center"][1], &v["center"][0]),
        (&v["lat"], &v["lon"]),
    ];
    let (lat, lng) = pairs
        .into_iter()
        .find_map(|(lat, lng)| Some((number(lat)?, number(lng)?)))?;
    Some(json!({ "name": name, "lat": lat, "lng": lng }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock_tests::{conn, mock, ok};

    #[tokio::test]
    async fn measures_roads_with_google_and_mapbox() {
        let ask = json!({ "from": { "lat": 26.85, "lng": 80.95 },
            "to": [{ "lat": 26.86, "lng": 80.96 }, { "lat": 7.0, "lng": 93.0 }] });
        let google = "/distanceMatrix/v2:computeRouteMatrix";
        let said = json!([{ "originIndex": 0, "destinationIndex": 1, "condition": "ROUTE_NOT_FOUND" },
            { "originIndex": 0, "destinationIndex": 0, "distanceMeters": 2100, "duration": "360s", "condition": "ROUTE_EXISTS" }]);
        let mapbox = "/directions-matrix/v1/mapbox/driving/80.95,26.85;80.96,26.86;93,7";
        let table = json!({ "code": "Ok", "distances": [[0, 2100.0, null]], "durations": [[0, 360.0, null]] });
        let (ctx, seen) = mock(vec![(google, ok(said)), (mapbox, ok(table))]).await;
        let with_key = json!({ "server_api_key": "sk-1" });
        let first = conn("google-maps", json!({}), with_key);
        let second = conn("mapbox", json!({ "public_token": "pk.1" }), json!({}));
        for c in [&first, &second] {
            let v = distance(&ctx, c, &ask).await.unwrap();
            assert_eq!(v["items"][0]["meters"].as_f64(), Some(2100.0), "{v}");
            assert_eq!(v["items"][0]["seconds"].as_f64(), Some(360.0));
            assert!(v["items"][1].is_null());
        }
        {
            let seen = seen.lock().unwrap();
            assert_eq!(seen[0].header("x-goog-api-key"), "sk-1");
            assert_eq!(seen[0].json()["travelMode"], "DRIVE");
            assert!(seen[1].query.contains("sources=0"), "{}", seen[1].query);
        }
        let keyless = conn("google-maps", json!({}), json!({}));
        let other = conn("tomtom", json!({}), json!({}));
        let many = json!({ "from": ask["from"], "to": vec![ask["from"].clone(); 25] });
        let odd = json!({ "from": ask["from"], "to": [{ "lat": 91, "lng": 0 }] });
        for (c, ask, why) in [
            (&keyless, &ask, "server key"),
            (&other, &ask, "Google Maps or Mapbox"),
            (&second, &many, "1 to 24"),
            (&second, &odd, "lat, lng"),
        ] {
            let e = distance(&ctx, c, ask).await.unwrap_err();
            assert!(e.contains(why), "{e}");
        }
    }

    #[tokio::test]
    async fn finds_an_address_with_every_provider() {
        let point = json!({ "type": "Point", "coordinates": [73.78, 18.55] });
        let feature = |props: Value| json!({ "features": [{ "properties": props, "geometry": point }, { "properties": {} }] });
        let (ctx, seen) = mock(vec![
            (
                "/maps/api/geocode/json",
                ok(json!({ "status": "OK", "results": [
                { "formatted_address": "12 Baner Road", "geometry": { "location": { "lat": 18.55, "lng": 73.78 } } }] })),
            ),
            (
                "/osm/search",
                ok(json!([{ "display_name": "12 Baner Road", "lat": "18.55", "lon": "73.78" }])),
            ),
            (
                "/search/geocode/v6/forward",
                ok(feature(json!({ "full_address": "12 Baner Road" }))),
            ),
            (
                "/geocoding/12%20Baner%20Road.json",
                ok(json!({ "features": [{ "place_name": "12 Baner Road", "center": [73.78, 18.55] }] })),
            ),
            (
                "/v1/geocode",
                ok(json!({ "items": [
                { "title": "12", "address": { "label": "12 Baner Road" }, "position": { "lat": 18.55, "lng": 73.78 } }] })),
            ),
            (
                "/maps/orbis/places/geocode",
                ok(feature(
                    json!({ "address": { "formattedAddress": "12 Baner Road" } }),
                )),
            ),
        ])
        .await;
        let ask = json!({ "address": " 12 Baner Road " });
        let key = json!({ "api_key": "k", "public_token": "pk.1", "geocoder_url": "https://osm.example/osm/" });
        for id in [
            "google-maps",
            "leaflet",
            "mapbox",
            "maptiler",
            "here",
            "tomtom",
        ] {
            let c = conn(id, key.clone(), json!({ "server_api_key": "sk-1" }));
            let v = geocode(&ctx, &c, &ask).await.unwrap();
            let want = json!([{ "name": "12 Baner Road", "lat": 18.55, "lng": 73.78 }]);
            assert_eq!(v["items"], want, "{id}: {v}");
        }
        assert_eq!(seen.lock().unwrap().len(), 6);
        let refused = json!({ "status": "REQUEST_DENIED", "error_message": "Not allowed" });
        let (ctx, _) = mock(vec![("/maps/api/geocode/json", ok(refused))]).await;
        let google = |secrets: Value| conn("google-maps", json!({}), secrets);
        let short = json!({ "address": "ab" });
        for (c, ask, why) in [
            (
                google(json!({ "server_api_key": "sk" })),
                &ask,
                "Not allowed",
            ),
            (google(json!({})), &ask, "server key"),
            (google(json!({})), &short, "3 to 300"),
            (conn("github", json!({}), json!({})), &ask, "does not find"),
        ] {
            let e = geocode(&ctx, &c, ask).await.unwrap_err();
            assert!(e.contains(why), "{e}");
        }
    }

    #[test]
    fn builds_tile_templates_with_credit() {
        let (url, credit) = tiles("maptiler", "k&1", "streets-v4", "2026").unwrap();
        assert_eq!(
            url,
            "https://api.maptiler.com/maps/streets-v4/256/{z}/{x}/{y}.png?key=k%261"
        );
        assert!(credit.contains("MapTiler") && credit.contains("OpenStreetMap"));
        let (url, credit) = tiles("here", "abc", "explore.day", "2026").unwrap();
        assert!(url.starts_with("https://maps.hereapi.com/v3/base/mc/{z}/{x}/{y}/png?"));
        assert!(url.ends_with("&apiKey=abc"));
        assert_eq!(credit, "© 2026 HERE");
        let (url, _) = tiles("tomtom", "abc", "street-dark", "2026").unwrap();
        assert!(url.contains("apiVersion=2") && url.contains("style=street-dark"));
        assert!(tiles("leaflet", "", "", "").is_none());
        assert_eq!(default_style("here"), "explore.day");
        assert!(supported("tomtom") && !supported("mapbox"));
    }
}
