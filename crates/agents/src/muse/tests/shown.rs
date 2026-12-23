//! What Boite shows of an account: its models and its plan.

use super::*;

#[test]
fn what_an_account_has_is_shown_in_words() {
    let row = |id: &str, label: &str| json!({ "modelId": id, "displayLabel": label, "providerId": "meta" });
    let spark = row("muse-spark-1.3", "muse-spark-1.3");
    let foreign = json!({ "modelId": "x", "displayLabel": "X", "providerId": "other" });
    let home = std::env::temp_dir().join(format!("boite-muse-{}", std::process::id()));
    let keep = |profile: &str, model: &str, tiers: Value| {
        let row = json!({ "model_id": model, "provider_id": "meta", "visibility": "visible",
            "reasoning_effort_variants": tiers });
        let file = home.join(format!("model-catalog/{profile}.json"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, json!({ "profile_id": profile, "rows": [row] }).to_string()).unwrap();
    };
    keep(
        "mine",
        "muse-spark-1.3",
        json!([{ "tier": "low", "description": "quick" }, { "tier": "medium" },
        { "tier": "bogus" }]),
    );
    keep("other", "m", json!([{ "tier": "none" }]));
    let known = catalog::efforts(home.to_str().unwrap(), &json!("mine"));
    assert_eq!(known["muse-spark-1.3"][0].description.as_deref(), Some("quick"));
    std::fs::remove_dir_all(&home).unwrap();
    let models = account::models(&json!({ "models": [spark, row("m", "Em"), foreign] }), &known);
    let shown: Vec<_> = models.iter().map(|model| (&*model.id, &*model.name, model.default)).collect();
    let expected = [("default", "Muse default", true), ("muse-spark-1.3", "Muse Spark 1.3", false), ("m", "Em", false)];
    assert_eq!(shown, expected);
    let efforts = |at: usize| {
        let efforts = models[at].effort.as_ref().unwrap();
        (efforts.levels.len(), efforts.default.as_deref())
    };
    assert_eq!((efforts(1), efforts(2)), ((2, Some("medium")), (5, Some("high"))));

    let window =
        |used: f64, minutes: Value| json!({ "usedPercent": used, "windowDurationMins": minutes, "resetsAtMs": 7 });
    let limits = account::limits(&json!({ "window": window(12.5, json!(300)), "weekly": window(130.0, Value::Null) }));
    let shown: Vec<_> = limits.windows.iter().map(|window| (&*window.label, window.used_percent)).collect();
    assert_eq!(shown, [("5 hours", 12.5), ("Weekly", 100.0)]);
}
