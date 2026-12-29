//! EasyMesh guest policies; only an active controller applies these profiles.
use crate::client::Router;
use crate::error::{Result, fail};
use serde_json::{Map, Value, json};

const METHOD: &str = "easymesh/config";

/// The main and guest rows of one profile, with only the fields a write needs.
fn bss(rows: &Value) -> Result<Value> {
    let missing = "router did not report main and guest Wi-Fi profiles";
    let Some([first, second]) = rows.as_array().map(Vec::as_slice) else { return fail(missing) };
    let mut out = Vec::new();
    for row in [first, second] {
        let strings = ["type", "ssid", "access", "authenc", "password"].map(|k| (k, &row[k]));
        let flags = ["enable", "hide"].map(|k| (k, &row[k]));
        if !row.is_object() {
            return fail(missing);
        }
        if !strings.iter().all(|(_, v)| v.is_string()) || !flags.iter().all(|(_, v)| v.is_boolean()) {
            return fail("router did not report a complete EasyMesh Wi-Fi profile");
        }
        let fields = strings.into_iter().chain(flags).map(|(k, v)| (k.to_owned(), v.clone()));
        out.push(Value::Object(fields.collect()));
    }
    let kinds = [&out[0]["type"], &out[1]["type"]];
    if kinds != ["main", "guest"] && kinds != ["guest", "main"] {
        return fail(missing);
    }
    Ok(out.into())
}

/// The shared profile as "all", then each enabled separate band by its name.
pub fn read_profiles(router: &mut Router) -> Result<Map<String, Value>> {
    let data = router.call(METHOD, ())?;
    if data["global"]["enable"] != true || data["global"]["role"] != "controller" {
        return fail("guest Wi-Fi requires an active EasyMesh controller; no changes made");
    }
    let mut profiles = Map::from_iter([("all".to_owned(), json!({"bss": bss(&data["wifi_all"])?}))]);
    let Some(bands) = data["wifi_band"].as_array() else {
        return fail("router did not report per-band EasyMesh settings");
    };
    let mut seen = vec!["all"];
    for row in bands {
        let (band, enable, separated) =
            (row["band"].as_str().unwrap_or_default(), row["enable"].as_bool(), row["separated"].as_bool());
        let (Some(enable), Some(separated), false) = (enable, separated, band.is_empty() || seen.contains(&band)) else {
            return fail("router did not report an unambiguous EasyMesh band");
        };
        seen.push(band);
        if enable && separated {
            let profile = json!({"band": band, "enable": true, "separated": true, "bss": bss(&row["bss"])?});
            profiles.insert(band.to_owned(), profile);
        }
    }
    Ok(profiles)
}

pub fn enabled(profile: &Value) -> bool {
    profile["bss"].as_array().into_iter().flatten().any(|row| row["type"] == "guest" && row["enable"] == true)
}

/// The requests that bring each named profile's guest network to the wanted state.
pub fn plan(profiles: &Map<String, Value>, wanted: &Map<String, Value>) -> Result<Vec<(String, Value)>> {
    let mut requests = Vec::new();
    for (key, state) in wanted {
        let Some(profile) = profiles.get(key) else {
            return fail("the saved guest Wi-Fi profile is no longer active");
        };
        if enabled(profile) == *state {
            continue;
        }
        let mut profile = profile.clone();
        for row in profile["bss"].as_array_mut().into_iter().flatten().filter(|row| row["type"] == "guest") {
            if *state == true && row["ssid"].as_str().unwrap_or_default().trim().is_empty() {
                return fail("set the guest network name in the EasyMesh admin page before enabling it");
            }
            row["enable"] = state.clone();
        }
        let params = if key == "all" {
            json!({"global": {"enable": true}, "wifi_all": profile["bss"]})
        } else {
            json!({"wifi_band": [profile]})
        };
        requests.push((METHOD.to_owned(), params));
    }
    Ok(requests)
}
