//! 100-Expression Contextual Emotion & Pose Selection Engine for DaFeiYu (大肥鱼).
//!
//! Maps 10 rich psychological/situational categories × 10 distinct expressions = 100 expression IDs
//! matching `macos-shell/Sources/CyberPetShell/Resources/Sprites/expressions.json`.
//! Tracks recent picks to avoid repetitive static poses while snapping instantaneously to
//! context-accurate cues (Cryo-ET microscopy, biology papers, Rust/Swift code, TRPG dice,
//! consumables, tsundere pouts, affection, shyness, dreams, and fatigue).

use pet_spine::ModulatorSnapshot;
use std::collections::VecDeque;
use std::sync::RwLock;

pub const ALL_CATEGORIES: [&str; 10] = [
    "joy",
    "affection",
    "grumpy",
    "curiosity",
    "science",
    "foodie",
    "sleepy",
    "shy",
    "stressed",
    "playful",
];

pub const JOY_EXPRS: [&str; 10] = [
    "joy_wave",
    "joy_peace",
    "joy_cheer",
    "joy_laugh",
    "joy_sparkle",
    "joy_twirl",
    "joy_thumbsup",
    "joy_clap",
    "joy_trophy",
    "joy_dance",
];

pub const AFFECTION_EXPRS: [&str; 10] = [
    "aff_hug_whale",
    "aff_heart_hands",
    "aff_headtilt",
    "aff_pat_enjoy",
    "aff_blush_smile",
    "aff_peek",
    "aff_flower",
    "aff_comfort",
    "aff_miss_you",
    "aff_wink_kiss",
];

pub const GRUMPY_EXPRS: [&str; 10] = [
    "grump_pout",
    "grump_huff",
    "grump_stomp",
    "grump_glare",
    "grump_smug",
    "grump_tease",
    "grump_eyeroll",
    "grump_grumble",
    "grump_jealous",
    "grump_no_way",
];

pub const CURIOSITY_EXPRS: [&str; 10] = [
    "cur_think_chin",
    "cur_magnify",
    "cur_lightbulb",
    "cur_question",
    "cur_whisper",
    "cur_pointing",
    "cur_chin_rest",
    "cur_browse_tablet",
    "cur_notes",
    "cur_detective",
];

pub const SCIENCE_EXPRS: [&str; 10] = [
    "sci_microscope",
    "sci_glasses",
    "sci_paper_read",
    "sci_labcoat",
    "sci_dna_wonder",
    "sci_whale_book",
    "sci_star_chart",
    "sci_code_laptop",
    "sci_wrench_forge",
    "sci_eureka_chalk",
];

pub const FOODIE_EXPRS: [&str; 10] = [
    "food_rice_bowl",
    "food_rice_chomp",
    "food_empty_bowl",
    "food_coffee",
    "food_cocoa",
    "food_cookie",
    "food_cake",
    "food_tea",
    "food_fish_snack",
    "food_full_belly",
];

pub const SLEEPY_EXPRS: [&str; 10] = [
    "sleep_yawn",
    "sleep_droopy",
    "sleep_curled",
    "sleep_pillow",
    "sleep_dream_float",
    "sleep_wakeup_messy",
    "sleep_grumpy_wake",
    "sleep_blanket",
    "sleep_stretch",
    "sleep_stargaze",
];

pub const SHY_EXPRS: [&str; 10] = [
    "shy_cover_face",
    "shy_fidget",
    "shy_shocked",
    "shy_flustered",
    "shy_sweat_smile",
    "shy_hiding_tail",
    "shy_oops",
    "shy_dizzy",
    "shy_freeze",
    "shy_relieved",
];

pub const STRESSED_EXPRS: [&str; 10] = [
    "stress_overtime",
    "stress_melted",
    "stress_crying",
    "stress_panic",
    "stress_heatpatch",
    "stress_sigh",
    "stress_bandage",
    "stress_rain",
    "stress_dramatic_faint",
    "stress_recover",
];

pub const PLAYFUL_EXPRS: [&str; 10] = [
    "play_headphones",
    "play_dice",
    "play_sunglasses",
    "play_gamepad",
    "play_camera",
    "play_paint",
    "play_crown",
    "play_magic_wand",
    "play_cat_ears",
    "play_salute",
];

/// Returns all 100 canonical expression IDs.
pub fn all_100_expression_ids() -> Vec<&'static str> {
    let mut out = Vec::with_capacity(100);
    for group in [
        &JOY_EXPRS,
        &AFFECTION_EXPRS,
        &GRUMPY_EXPRS,
        &CURIOSITY_EXPRS,
        &SCIENCE_EXPRS,
        &FOODIE_EXPRS,
        &SLEEPY_EXPRS,
        &SHY_EXPRS,
        &STRESSED_EXPRS,
        &PLAYFUL_EXPRS,
    ] {
        out.extend_from_slice(group);
    }
    out
}

pub fn expressions_for_category(category: &str) -> &'static [&'static str] {
    match category {
        "joy" | "active_happy" => &JOY_EXPRS,
        "affection" => &AFFECTION_EXPRS,
        "grumpy" | "grumpy_tired" => &GRUMPY_EXPRS,
        "curiosity" | "surfing_idle" => &CURIOSITY_EXPRS,
        "science" => &SCIENCE_EXPRS,
        "foodie" | "eating_happy" => &FOODIE_EXPRS,
        "sleepy" | "drowsy_blinking" | "sleeping_nrem" | "dreaming_rem" => &SLEEPY_EXPRS,
        "shy" => &SHY_EXPRS,
        "stressed" | "stressed_overtime" => &STRESSED_EXPRS,
        "playful" => &PLAYFUL_EXPRS,
        _ => &JOY_EXPRS,
    }
}

pub fn is_valid_expression_id(id: &str) -> bool {
    all_100_expression_ids().contains(&id)
}

/// Stateful anti-repetition expression selector living inside `BrainEngine`.
pub struct ExpressionPicker {
    recent: RwLock<VecDeque<String>>,
    cursor: std::sync::atomic::AtomicUsize,
}

impl Default for ExpressionPicker {
    fn default() -> Self {
        Self::new()
    }
}

impl ExpressionPicker {
    pub fn new() -> Self {
        Self {
            recent: RwLock::new(VecDeque::with_capacity(12)),
            cursor: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn record_and_return(&self, id: &str) -> String {
        let s = id.to_string();
        if let Ok(mut g) = self.recent.write() {
            if g.front().map(String::as_str) != Some(id) {
                g.push_front(s.clone());
                while g.len() > 8 {
                    g.pop_back();
                }
            }
        }
        s
    }

    fn choose_fresh(&self, candidates: &[&'static str], seed_str: &str) -> String {
        if candidates.is_empty() {
            return "joy_wave".to_string();
        }
        let recent_snapshot: Vec<String> = self
            .recent
            .read()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default();

        let step = self
            .cursor
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let hash = seed_str
            .bytes()
            .fold(step, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));

        // Prefer a candidate not used in the last few turns so DaFeiYu looks lively & varied!
        for offset in 0..candidates.len() {
            let pick = candidates[(hash + offset) % candidates.len()];
            if !recent_snapshot.iter().take(4).any(|r| r == pick) {
                return self.record_and_return(pick);
            }
        }
        self.record_and_return(candidates[hash % candidates.len()])
    }

    /// Picks an immediate 100-catalog expression when the host sends a message (T=0ms reflex).
    pub fn pick_instant_dialog(
        &self,
        prompt: &str,
        jev_category: &str,
        snap: &ModulatorSnapshot,
    ) -> String {
        let p = prompt.to_lowercase();

        // 1. High-precision contextual keyword triggers across all 100 expressions
        if let Some(specific) = match_specific_candidates(&p) {
            return self.choose_fresh(specific, &p);
        }

        // 2. Physiology, Cardiac, Sleep & Hormone overrides when strongly active
        if snap.sleep_inertia_secs > 0 {
            return self.choose_fresh(&["sleep_grumpy_wake", "sleep_wakeup_messy"], &p);
        }
        if snap.stamina < 22.0 && jev_category == "joy" {
            return self.choose_fresh(&["food_empty_bowl", "sleep_yawn", "stress_melted"], &p);
        }
        if (snap.sleep_drive >= 0.70 || snap.sleep_debt >= 0.55)
            && matches!(jev_category, "joy" | "curiosity")
        {
            return self.choose_fresh(&["sleep_yawn", "sleep_droopy", "sleep_stargaze"], &p);
        }
        if snap.cortisol_stress >= 0.55
            && snap.heart_rate_bpm >= snap.resting_hr_bpm + 14.0
            && jev_category == "joy"
        {
            return self.choose_fresh(&["stress_overtime", "stress_sigh", "stress_panic"], &p);
        }
        if snap.hormone_phase == "menstrual"
            && snap.somatic_tags.iter().any(|t| t.contains("小腹坠胀"))
            && jev_category == "joy"
        {
            return self.choose_fresh(&["stress_heatpatch", "food_cocoa", "aff_hug_whale"], &p);
        }
        if snap.heart_rate_bpm >= snap.resting_hr_bpm + 5.0
            && snap.oxytocin_bond >= 0.65
            && jev_category == "affection"
        {
            return self.choose_fresh(&["aff_blush_smile", "shy_flustered", "aff_heart_hands"], &p);
        }
        if snap.hormone_phase == "ovulatory"
            && snap.cognitive_entropy >= 0.66
            && jev_category == "joy"
        {
            return self.choose_fresh(&["joy_sparkle", "joy_twirl", "cur_lightbulb", "joy_cheer"], &p);
        }

        // 3. Map Jev System-1 category (or legacy pose hint) into a rich non-repeating variation
        let pool = match jev_category {
            "grumpy" | "grumpy_tired" => &[
                "grump_pout",
                "grump_huff",
                "grump_glare",
                "grump_grumble",
                "grump_eyeroll",
            ][..],
            "affection" => &[
                "aff_headtilt",
                "aff_blush_smile",
                "aff_hug_whale",
                "aff_heart_hands",
                "aff_peek",
            ][..],
            "science" => &[
                "sci_glasses",
                "sci_paper_read",
                "sci_microscope",
                "sci_star_chart",
                "sci_code_laptop",
            ][..],
            "curiosity" | "surfing_idle" => &[
                "cur_think_chin",
                "cur_magnify",
                "cur_chin_rest",
                "cur_browse_tablet",
                "cur_notes",
                "cur_detective",
            ][..],
            "foodie" | "eating_happy" => &[
                "food_rice_bowl",
                "food_rice_chomp",
                "food_cocoa",
                "food_coffee",
                "food_cookie",
            ][..],
            "sleepy" | "drowsy_blinking" => &[
                "sleep_yawn",
                "sleep_droopy",
                "sleep_pillow",
                "sleep_blanket",
                "sleep_stargaze",
            ][..],
            "shy" => &[
                "shy_cover_face",
                "shy_fidget",
                "shy_flustered",
                "shy_hiding_tail",
                "shy_sweat_smile",
            ][..],
            "stressed" | "stressed_overtime" => &[
                "stress_overtime",
                "stress_sigh",
                "stress_melted",
                "stress_panic",
                "stress_rain",
            ][..],
            "playful" => &[
                "play_headphones",
                "play_dice",
                "play_sunglasses",
                "play_cat_ears",
                "play_salute",
                "play_magic_wand",
            ][..],
            _ => &[
                "joy_wave",
                "joy_peace",
                "joy_sparkle",
                "joy_twirl",
                "joy_thumbsup",
                "aff_headtilt",
                "cur_chin_rest",
            ][..],
        };
        self.choose_fresh(pool, &p)
    }

    /// Refines the expression once DaFeiYu's own reply text is generated so her face matches
    /// what she ACTUALLY said (e.g., laughing, teasing, blushing, explaining biology/code, comforting)!
    pub fn pick_reply_expression(
        &self,
        prompt: &str,
        reply: &str,
        initial_expr: &str,
        snap: &ModulatorSnapshot,
    ) -> String {
        let r = reply.to_lowercase();
        let p = prompt.to_lowercase();

        // Strong reply-tone signals override generic baseline
        if ["😤", "💢", "😠", "😡", "哼", "被骂", "哪儿傻", "死个明白", "生气", "不服", "欺负", "鼓脸", "才不傻", "坏主人", "咬你"]
            .iter()
            .any(|k| r.contains(k))
        {
            if r.contains("哼哼") || r.contains("早就") || r.contains("厉害吧") {
                return self.record_and_return("grump_smug");
            }
            if r.contains("略") || r.contains("鬼脸") {
                return self.record_and_return("grump_tease");
            }
            if r.contains("吃醋") || r.contains("别的") || r.contains("养鱼") {
                return self.record_and_return("grump_jealous");
            }
            return self.choose_fresh(&["grump_pout", "grump_huff", "grump_stomp", "grump_glare"], &r);
        }

        if ["哈哈", "笑死", "😂", "😆", "🤣", "乐死"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["joy_laugh", "joy_dance", "joy_peace"], &r);
        }

        if ["害羞", "脸红", "别夸", "😳", "不好意思", "捂脸"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["shy_cover_face", "shy_flustered", "aff_blush_smile"], &r);
        }

        if ["对不起", "抱歉", "搞砸", "糟糕", "失误", "错怪"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["shy_oops", "shy_sweat_smile", "stress_bandage"], &r);
        }

        if ["呜呜", "委屈", "泪", "😭", "😢", "心疼"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["stress_crying", "aff_comfort", "stress_bandage"], &r);
        }

        if ["黑眼圈", "加班", "硬撑", "崩溃", "报错", "头大", "😰", "🤯"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["stress_overtime", "stress_panic", "stress_sigh"], &r);
        }

        if ["晚安", "好困", "打哈欠", "眯一会儿", "早点睡", "😴", "💤", "困啦"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["sleep_yawn", "sleep_pillow", "sleep_stargaze", "aff_wink_kiss"], &r);
        }

        if ["电镜", "cryo", "显微", "断层", "生物", "细胞", "蛋白", "dna", "基因", "论文", "图谱", "沙盒工具", "inspect_"]
            .iter()
            .any(|k| r.contains(k))
        {
            if let Some(spec) = match_specific_candidates(&r) {
                return self.choose_fresh(spec, &r);
            }
            return self.choose_fresh(
                &["sci_microscope", "sci_paper_read", "sci_dna_wonder", "sci_star_chart", "sci_glasses"],
                &r,
            );
        }

        if ["跑团", "coc", "骰子", "守秘人", "chatcoc", "大成功", "大失败"].iter().any(|k| r.contains(k)) {
            return self.record_and_return("play_dice");
        }

        if ["白米饭", "🍚", "干饭", "真香", "炫饭"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["food_rice_bowl", "food_rice_chomp"], &r);
        }
        if ["咖啡", "美式", "拿铁"].iter().any(|k| r.contains(k)) {
            return self.record_and_return("food_coffee");
        }
        if ["热可可", "可可", "奶茶"].iter().any(|k| r.contains(k)) {
            return self.record_and_return("food_cocoa");
        }

        if ["抱抱", "贴贴", "陪你", "一直都在", "喜欢你", "🥰", "💙", "♥"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["aff_heart_hands", "aff_hug_whale", "aff_comfort", "aff_flower"], &r);
        }

        if ["灵光一闪", "原来如此", "想通", "发现", "点子"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["cur_lightbulb", "sci_eureka_chalk", "cur_pointing"], &r);
        }

        if ["偷偷", "悄悄", "秘密", "八卦"].iter().any(|k| r.contains(k)) {
            return self.record_and_return("cur_whisper");
        }

        if ["收到", "交给我", "搞定", "没问题", "稳"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["play_salute", "joy_thumbsup", "joy_clap"], &r);
        }

        if ["厉害", "太棒", "牛", "恭喜", "赢", "✨", "🎉"].iter().any(|k| r.contains(k)) {
            return self.choose_fresh(&["joy_sparkle", "joy_cheer", "joy_clap", "joy_trophy"], &r);
        }

        // Preserve valid 100-catalog initial expression if already specific, otherwise pick fresh from prompt/snap
        if is_valid_expression_id(initial_expr) {
            return self.record_and_return(initial_expr);
        }
        self.pick_instant_dialog(&p, initial_expr, snap)
    }

    /// Picks a lively expression for autonomous background activities (studying papers, forging tools, surfing, dreaming).
    pub fn pick_for_activity(&self, kind: &str, context: &str) -> String {
        let c = context.to_lowercase();
        match kind {
            "forge_tool" => self.record_and_return("sci_wrench_forge"),
            "study_paper" => {
                if c.contains("cryo") || c.contains("microscop") || c.contains("电镜") || c.contains("electron") {
                    self.choose_fresh(&["sci_microscope", "sci_labcoat", "sci_paper_read"], &c)
                } else if c.contains("dna") || c.contains("cell") || c.contains("bio") || c.contains("fibroblast") || c.contains("protein") {
                    self.choose_fresh(&["sci_dna_wonder", "sci_labcoat", "sci_paper_read"], &c)
                } else if c.contains(".rs") || c.contains("code") || c.contains("rust") || c.contains("swift") {
                    self.choose_fresh(&["sci_code_laptop", "sci_glasses", "cur_notes"], &c)
                } else {
                    self.choose_fresh(&["sci_paper_read", "sci_glasses", "sci_star_chart", "cur_notes"], &c)
                }
            }
            "web_surf" => self.choose_fresh(&["cur_browse_tablet", "cur_magnify", "sci_whale_book"], &c),
            "rem_dream" => self.record_and_return("sleep_dream_float"),
            "nrem_sleep" => self.choose_fresh(&["sleep_curled", "sleep_pillow"], &c),
            "tidy_kg" => self.choose_fresh(&["sci_star_chart", "cur_notes", "cur_detective"], &c),
            "daydream" => self.choose_fresh(&["sleep_stargaze", "cur_chin_rest", "play_headphones", "aff_hug_whale"], &c),
            "explore_host" => self.choose_fresh(&["cur_magnify", "cur_detective", "cur_notes"], &c),
            "consumable" => {
                if c.contains("rice") || c.contains("米饭") {
                    self.choose_fresh(&["food_rice_bowl", "food_rice_chomp"], &c)
                } else if c.contains("coffee") || c.contains("咖啡") {
                    self.record_and_return("food_coffee")
                } else if c.contains("cocoa") || c.contains("可可") {
                    self.record_and_return("food_cocoa")
                } else if c.contains("heat") || c.contains("暖贴") {
                    self.record_and_return("stress_heatpatch")
                } else if c.contains("snack") || c.contains("饼干") {
                    self.choose_fresh(&["food_cookie", "food_cake", "food_fish_snack"], &c)
                } else {
                    self.record_and_return("food_rice_bowl")
                }
            }
            _ => self.choose_fresh(&["joy_wave", "aff_headtilt", "cur_chin_rest"], &c),
        }
    }
}

fn match_specific_candidates(lower: &str) -> Option<&'static [&'static str]> {
    // Tsundere / scolded / teased
    if ["傻", "笨", "蠢", "滚", "讨厌", "气死", "坏鱼", "废", "垃圾", "骂", "烦死"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["grump_pout", "grump_huff", "grump_stomp", "grump_glare"]);
    }
    if ["吃醋", "别的ai", "chatgpt", "claude", "养鱼"].iter().any(|k| lower.contains(k)) {
        return Some(&["grump_jealous", "grump_pout", "grump_glare"]);
    }
    if ["无语", "服了", "离谱", "就这"].iter().any(|k| lower.contains(k)) {
        return Some(&["grump_eyeroll", "grump_grumble"]);
    }

    // Science & host research domain (Cryo-ET, Biology, Papers, Code, Tool forging, KG)
    if ["电镜", "cryo", "cryo-et", "显微", "断层", "tem", "sem", "fib"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["sci_microscope", "sci_labcoat", "sci_glasses"]);
    }
    if ["dna", "基因", "rna", "蛋白", "细胞", "生物", "分子", "生命", "皮肤", "神经"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["sci_dna_wonder", "sci_labcoat", "sci_paper_read"]);
    }
    if ["论文", "paper", "pdf", "文献", "zotero", "期刊", "摘要", "读了啥"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["sci_paper_read", "sci_glasses", "cur_notes"]);
    }
    if ["图谱", "知识图谱", "索引", "关联", "脑图"].iter().any(|k| lower.contains(k)) {
        return Some(&["sci_star_chart", "cur_notes", "cur_lightbulb"]);
    }
    if ["沙盒", "造工具", "工具", "脚本", "升级工具", "锻造"].iter().any(|k| lower.contains(k)) {
        return Some(&["sci_wrench_forge", "sci_code_laptop"]);
    }
    if ["代码", "rust", "swift", "python", "编译", "gpu", "wgpu", "编程", "架构"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["sci_code_laptop", "sci_glasses", "sci_eureka_chalk"]);
    }
    if ["公式", "数学", "推导", "理论", "算法"].iter().any(|k| lower.contains(k)) {
        return Some(&["sci_eureka_chalk", "sci_glasses"]);
    }

    // Playful hobbies (TRPG / games / music / art)
    if ["跑团", "coc", "trpg", "骰子", "chatcoc", "守秘人", "大成功", "大失败"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["play_dice", "play_magic_wand"]);
    }
    if ["听歌", "音乐", "bgm", "耳机", "旋律"].iter().any(|k| lower.contains(k)) {
        return Some(&["play_headphones", "joy_dance"]);
    }
    if ["打游戏", "游戏", "手柄", "steam", "rge", "socialsim"].iter().any(|k| lower.contains(k)) {
        return Some(&["play_gamepad", "play_dice", "joy_cheer"]);
    }
    if ["画画", "表情", "设计", "ui", "好看"].iter().any(|k| lower.contains(k)) {
        return Some(&["play_paint", "play_camera", "joy_twirl"]);
    }
    if ["墨镜", "帅", "酷", "大佬"].iter().any(|k| lower.contains(k)) {
        return Some(&["play_sunglasses", "play_crown", "joy_sparkle"]);
    }
    if ["喵", "猫", "卖萌"].iter().any(|k| lower.contains(k)) {
        return Some(&["play_cat_ears", "joy_peace"]);
    }

    // Foodie
    if ["白米饭", "米饭", "干饭", "吃饭", "投喂"].iter().any(|k| lower.contains(k)) {
        return Some(&["food_rice_bowl", "food_rice_chomp"]);
    }
    if ["饿", "没吃", "空碗"].iter().any(|k| lower.contains(k)) {
        return Some(&["food_empty_bowl", "grump_pout"]);
    }
    if ["咖啡", "美式", "拿铁", "续命"].iter().any(|k| lower.contains(k)) {
        return Some(&["food_coffee", "food_tea"]);
    }
    if ["可可", "奶茶", "热饮"].iter().any(|k| lower.contains(k)) {
        return Some(&["food_cocoa", "food_cake"]);
    }
    if ["蛋糕", "甜点", "饼干", "零食", "下午茶"].iter().any(|k| lower.contains(k)) {
        return Some(&["food_cake", "food_cookie", "food_tea", "food_fish_snack"]);
    }

    // Affection & Shyness
    if ["摸摸", "摸头", "rua", "顺毛"].iter().any(|k| lower.contains(k)) {
        return Some(&["aff_pat_enjoy", "aff_blush_smile"]);
    }
    if ["抱抱", "难过", "安慰", "沮丧", "低落", "emo"].iter().any(|k| lower.contains(k)) {
        return Some(&["aff_comfort", "aff_hug_whale", "aff_flower"]);
    }
    if ["喜欢你", "爱你", "比心", "可爱", "乖", "贴贴", "陪我"].iter().any(|k| lower.contains(k)) {
        return Some(&["aff_heart_hands", "aff_blush_smile", "shy_cover_face", "aff_hug_whale"]);
    }
    if ["想你", "好久没", "无聊"].iter().any(|k| lower.contains(k)) {
        return Some(&["aff_miss_you", "aff_peek", "aff_hug_whale"]);
    }
    if ["害羞", "脸红", "夸"].iter().any(|k| lower.contains(k)) {
        return Some(&["shy_cover_face", "shy_flustered", "shy_fidget"]);
    }
    if ["吓", "卧槽", "天哪", "震惊", "真的假的"].iter().any(|k| lower.contains(k)) {
        return Some(&["shy_shocked", "shy_freeze"]);
    }

    // Sleepy / Dreaming
    if ["做梦", "梦境", "rem"].iter().any(|k| lower.contains(k)) {
        return Some(&["sleep_dream_float", "sleep_stargaze"]);
    }
    if ["晚安", "睡觉", "午睡", "睡了"].iter().any(|k| lower.contains(k)) {
        return Some(&["sleep_curled", "sleep_pillow", "sleep_blanket", "aff_wink_kiss"]);
    }
    if ["好困", "困了", "熬夜", "打哈欠"].iter().any(|k| lower.contains(k)) {
        return Some(&["sleep_yawn", "sleep_droopy", "sleep_stargaze"]);
    }
    if ["早安", "早上好", "起床", "刚醒"].iter().any(|k| lower.contains(k)) {
        return Some(&["sleep_stretch", "sleep_wakeup_messy", "joy_wave"]);
    }

    // Stressed / Overtime
    if ["加班", "deadline", "赶稿", "爆肝", "累瘫", "崩溃", "报错", "救命"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["stress_overtime", "stress_panic", "stress_melted", "stress_sigh"]);
    }
    if ["发烧", "头疼", "生病", "不舒服"].iter().any(|k| lower.contains(k)) {
        return Some(&["stress_heatpatch", "stress_bandage", "aff_comfort"]);
    }

    // Curiosity / Surfing / Asking what she is doing
    if ["干嘛", "在做什么", "在忙什么", "在看啥", "冲浪", "上网", "查一下", "搜索", "http://", "https://"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["cur_browse_tablet", "cur_magnify", "cur_pointing"]);
    }
    if ["为什么", "怎么回事", "猜", "推理", "侦探", "了解我", "我是做什么"]
        .iter()
        .any(|k| lower.contains(k))
    {
        return Some(&["cur_detective", "cur_think_chin", "cur_magnify", "cur_lightbulb"]);
    }

    // Greeting / Joy
    if ["你好", "嗨", "在吗", "hello", "hi"].iter().any(|k| lower.contains(k)) {
        return Some(&["joy_wave", "aff_peek", "joy_peace"]);
    }
    if ["哈哈", "笑死", "搞笑"].iter().any(|k| lower.contains(k)) {
        return Some(&["joy_laugh", "joy_dance"]);
    }
    if ["加油", "冲", "太棒", "恭喜", "搞定", "完成", "成功"].iter().any(|k| lower.contains(k)) {
        return Some(&["joy_cheer", "joy_clap", "joy_thumbsup", "joy_trophy"]);
    }

    None
}
