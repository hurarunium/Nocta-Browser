//! 設定画面で選べること(P-18。設計書の補足 browser-design-phase5-20261209)。
//! どれも、もとからある動きを「どうするか」だけ。値は SQLite の settings の表に、キーと値で置く。
//! 配色と左の帯の幅は、窓の作りに関わるので state.rs が持つ。
//!
//! ロックの順: state.rs は、状態のロックを持ったまま、ここ(json・new_tab_is_home)を呼ぶ。ここからは state を呼ばない。

use super::store;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// 選ぶ設定のキーと、選べる値(はじめが既定)。完成図の DEFAULT_SETTINGS と同じ
const CHOICES: &[(&str, &[&str])] = &[
    // タブを閉じたあとに移る先: 直前に見ていたタブ・左(上)・右(下)
    ("after_close", &["recent", "left", "right"]),
    // 新しいタブで開くもの
    ("new_tab", &["home", "blank"]),
    // 見ていない裏のタブを眠らせるまでの時間(分)・眠らせない(sleep.rs)
    ("sleep_tabs", &["30", "60", "never"]),
    // 起動したとき: 前回のタブを開く・ホームを開く(前回のタブは残す)
    ("startup", &["restore", "home"]),
    // ページからの許可(カメラ・マイク・通知・位置情報など): 毎回たずねる・すべて断る
    ("permissions", &["ask", "deny"]),
    // ホームの背景: 時間で変わる情景・自分の絵
    ("home_background", &["scene", "picture"]),
    // 広告と追跡を止めるか(blocker.rs)
    ("blocking", &["on", "off"]),
    // 日本向けの広告の規則(AdGuard Japanese)も使うか
    ("blocking_japan", &["on", "off"]),
];

/// ジェスチャーのなぞる向き(固定の5つ)と、既定のすること
pub const GESTURES: &[(&str, &str)] =
    &[("DR", "closeTab"), ("L", "back"), ("R", "forward"), ("D", "newTab"), ("UD", "reload")];

/// ジェスチャーに選べること(完成図の ACTION_LABELS)
pub const ACTIONS: &[(&str, &str)] = &[
    ("closeTab", "タブを閉じる"),
    ("back", "戻る"),
    ("forward", "進む"),
    ("newTab", "新しいタブ"),
    ("reload", "再読み込み"),
    ("home", "ホームを開く"),
    ("nextWorkspace", "次のワークスペース"),
    ("none", "何もしない"),
];

/// ジェスチャーの割り当ての、表のキーの頭(gesture.DR など)
const GESTURE_PREFIX: &str = "gesture.";

static VALUES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashMap<String, String>) -> T) -> T {
    let mut guard = VALUES.lock().expect("設定をロックできませんでした");
    f(guard.get_or_insert_with(HashMap::new))
}

/// 値が、そのキーで選べるものか
fn allowed(key: &str, value: &str) -> bool {
    if let Some(dirs) = key.strip_prefix(GESTURE_PREFIX) {
        return GESTURES.iter().any(|(d, _)| *d == dirs) && ACTIONS.iter().any(|(a, _)| *a == value);
    }
    CHOICES.iter().any(|(k, values)| *k == key && values.contains(&value))
}

/// キーの既定の値
fn default_of(key: &str) -> &'static str {
    if let Some(dirs) = key.strip_prefix(GESTURE_PREFIX) {
        return GESTURES.iter().find(|(d, _)| *d == dirs).map_or("none", |(_, a)| a);
    }
    CHOICES.iter().find(|(k, _)| *k == key).map_or("", |(_, values)| values[0])
}

/// 起動したときに、保存していた値を入れる。選べない値(古い版の値など)は捨てる
pub fn restore(saved: &[(String, String)]) {
    with(|values| {
        for (key, value) in saved {
            if allowed(key, value) {
                values.insert(key.clone(), value.clone());
            }
        }
    });
}

/// いまの値(無ければ既定)
pub fn get(key: &str) -> String {
    with(|values| values.get(key).cloned()).unwrap_or_else(|| default_of(key).to_string())
}

/// 値を変えて保存する。選べない値なら false(何もしない)
pub fn set(key: &str, value: &str) -> bool {
    if !allowed(key, value) {
        return false;
    }
    with(|values| values.insert(key.to_string(), value.to_string()));
    store::save_setting(key, value);
    true
}

/// なぞった向きに割り当てたこと(割り当ての無い向きは None)
pub fn gesture_action(dirs: &str) -> Option<String> {
    GESTURES.iter().any(|(d, _)| *d == dirs).then(|| get(&format!("{GESTURE_PREFIX}{dirs}")))
}

/// することの名前(吹き出しに出す)
pub fn action_label(action: &str) -> &'static str {
    ACTIONS.iter().find(|(a, _)| *a == action).map_or("", |(_, label)| label)
}

/// 新しいタブでホームを出すか(false なら空白のページ)
pub fn new_tab_is_home() -> bool {
    get("new_tab") == "home"
}

/// 画面に送る形(ui/src/common/types.ts の Settings)
pub fn json() -> Value {
    let mut out = Map::new();
    for (key, _) in CHOICES {
        out.insert((*key).to_string(), json!(get(key)));
    }
    let gestures: Map<String, Value> =
        GESTURES.iter().map(|(dirs, _)| ((*dirs).to_string(), json!(get(&format!("{GESTURE_PREFIX}{dirs}"))))).collect();
    out.insert("gestures".to_string(), Value::Object(gestures));
    Value::Object(out)
}
