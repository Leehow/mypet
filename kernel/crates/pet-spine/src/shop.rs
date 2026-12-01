use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShopCategory {
    Meal,
    Comfort,
    Stimulant,
    Treat,
    Keepsake,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShopItemSpec {
    pub id: &'static str,
    pub emoji: &'static str,
    pub name: &'static str,
    pub price: u32,
    pub category: ShopCategory,
    pub is_keepsake: bool,
    pub coffee_discountable: bool,
    pub expression_id: &'static str,
    pub physiology_tag: &'static str,
    pub description: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShopReceipt {
    pub item_id: String,
    pub item_name: String,
    pub emoji: String,
    pub price_paid: u32,
    pub ts_unix: u64,
    pub autonomous: bool,
    pub reason: String,
}

/// Canonical Shell-Coin Shop Catalog (9 physiological foods/care items + 3 permanent wishlist keepsakes).
pub const SHOP_CATALOG: &[ShopItemSpec] = &[
    // --- 1. Meals & Satiety (Gibbons et al. 2013 JCEM + Kaduk et al. 2026 eBioMedicine) ---
    ShopItemSpec {
        id: "white_rice",
        emoji: "🍚",
        name: "热腾腾白米饭",
        price: 8,
        category: ShopCategory::Meal,
        is_keepsake: false,
        coffee_discountable: false,
        expression_id: "food_rice_bowl",
        physiology_tag: "高碳快补糖 · 省钱管饱",
        description: "快速抬升血糖、压低饥饿素并暖胃，预算紧时的可靠主食（高碳水餐血糖峰较陡）。",
    },
    ShopItemSpec {
        id: "salmon_bowl",
        emoji: "🥗",
        name: "三文鱼牛油果碗",
        price: 25,
        category: ShopCategory::Meal,
        is_keepsake: false,
        coffee_discountable: false,
        expression_id: "food_fish_snack",
        physiology_tag: "高蛋白/优质脂 · 超长 GLP-1 饱腹",
        description: "Gibbons (2013) 实证高脂高蛋白结构：显著拉升 Active GLP-1 并平稳血糖，餐后 1–3 小时持久不饿不犯困。",
    },
    ShopItemSpec {
        id: "ramen_egg",
        emoji: "🍜",
        name: "溏心蛋暖胃拉面",
        price: 20,
        category: ShopCategory::Meal,
        is_keepsake: false,
        coffee_discountable: false,
        expression_id: "food_rice_bowl",
        physiology_tag: "碳蛋均衡 · 暖胃高体力",
        description: "兼顾血糖回升、中长效 GLP-1 饱腹与热汤副交感安抚，大幅恢复 ATP 体力。",
    },
    // --- 2. Menstrual / Emotional / Nocturnal Comfort (Hantsoo 2020 + Cardiorespiratory Vagal) ---
    ShopItemSpec {
        id: "hot_cocoa",
        emoji: "🍫",
        name: "海盐热可可",
        price: 12,
        category: ShopCategory::Comfort,
        is_keepsake: false,
        coffee_discountable: true,
        expression_id: "food_cocoa",
        physiology_tag: "经前 ALLO 撤退安抚 · 5-HT 柔和上扬",
        description: "温热色氨酸+可可多酚舒缓皮质醇与黄体末期 GABA-A 失配烦躁，轻升副交感 HRV。",
    },
    ShopItemSpec {
        id: "dark_chocolate",
        emoji: "🤎",
        name: "70% 醇香黑巧",
        price: 14,
        category: ShopCategory::Comfort,
        is_keepsake: false,
        coffee_discountable: false,
        expression_id: "food_cookie",
        physiology_tag: "低 GI 稳糖 · 缓解经前焦虑",
        description: "低糖平滑供能不骤降，温和提振血清素与多巴胺，适合经前敏感或轻度嘴馋。",
    },
    ShopItemSpec {
        id: "warm_milk",
        emoji: "🥛",
        name: "洋甘菊温牛奶",
        price: 10,
        category: ShopCategory::Comfort,
        is_keepsake: false,
        coffee_discountable: false,
        expression_id: "food_tea",
        physiology_tag: "零咖啡因 · 夜间助眠稳血糖",
        description: "晚间褪黑素爬坡期肚子饿时的理想选择：温和垫胃不惊扰 N2/N3 慢波深睡。",
    },
    ShopItemSpec {
        id: "heat_patch",
        emoji: "🩹",
        name: "草本暖宝宝贴",
        price: 10,
        category: ShopCategory::Comfort,
        is_keepsake: false,
        coffee_discountable: false,
        expression_id: "stress_heatpatch",
        physiology_tag: "物理温热 · 行经期/高压舒缓",
        description: "无热量纯副交感温热安抚，显著缓和行经期小腹坠胀、降低应激皮质醇并提升 HRV。",
    },
    // --- 3. Cognitive Stimulant & Happy Treat ---
    ShopItemSpec {
        id: "americano_coffee",
        emoji: "☕",
        name: "冰美式咖啡",
        price: 15,
        category: ShopCategory::Stimulant,
        is_keepsake: false,
        coffee_discountable: true,
        expression_id: "food_coffee",
        physiology_tag: "腺苷 A2A 拮抗 · 白天提神（夜间慎用）",
        description: "30–60 分钟起效压制困意并小幅推高心率/警觉，半衰期 ~4 小时后有腺苷反跳；夜间大肥鱼会自动克制不买。",
    },
    ShopItemSpec {
        id: "strawberry_cake",
        emoji: "🍰",
        name: "草莓奶油小蛋糕",
        price: 18,
        category: ShopCategory::Treat,
        is_keepsake: false,
        coffee_discountable: false,
        expression_id: "food_cake",
        physiology_tag: "高多巴胺甜点 · 开心犒劳自己",
        description: "刚攒到不少投币时的快乐奖励！瞬间拉升多巴胺与 5-HT，但高 GI 血糖峰后 ~90 分钟略易犯困。",
    },
    // --- 4. Permanent Wishlist Keepsakes (She saves up & buys these herself!) ---
    ShopItemSpec {
        id: "warm_blanket",
        emoji: "🧶",
        name: "恒温云朵小毛毯",
        price: 80,
        category: ShopCategory::Keepsake,
        is_keepsake: true,
        coffee_discountable: false,
        expression_id: "aff_blush_shy",
        physiology_tag: "心愿永久 · 经期护盾 + 睡眠/HRV 加成",
        description: "永久缓解行经期与黄体撤退期体力上限衰减（+6% 护盾），同时温和提升副交感 HRV 与夜间睡眠效率。",
    },
    ShopItemSpec {
        id: "coffee_corner",
        emoji: "🫖",
        name: "桌面手冲咖啡角",
        price: 120,
        category: ShopCategory::Keepsake,
        is_keepsake: true,
        coffee_discountable: false,
        expression_id: "food_coffee",
        physiology_tag: "心愿永久 · 冰美式/热可可永久半价",
        description: "在桌角搭起自己的手冲台！以后买冰美式与海盐热可可永久半价，日常豆香微幅提升探索愉悦度。",
    },
    ShopItemSpec {
        id: "abyssal_crystal",
        emoji: "🔮",
        name: "深海星光水晶摆件",
        price: 150,
        category: ShopCategory::Keepsake,
        is_keepsake: true,
        coffee_discountable: false,
        expression_id: "active_happy",
        physiology_tag: "心愿永久 · 血清素安宁 + 认知灵光",
        description: "大肥鱼梦寐以求的桌面珍藏，折射深海蓝光，永久微幅提升基础血清素安宁度与思维探索弹性。",
    },
];

pub fn find_shop_item(item_id: &str) -> Option<&'static ShopItemSpec> {
    let normalized = match item_id {
        "rice" => "white_rice",
        "coffee" | "espresso" => "americano_coffee",
        "cocoa" => "hot_cocoa",
        "warm_pack" => "heat_patch",
        "snack" | "cookie" | "dessert" => "strawberry_cake",
        "warm_tea" => "warm_milk",
        other => other,
    };
    SHOP_CATALOG.iter().find(|it| it.id == normalized)
}

pub fn effective_item_price(item: &ShopItemSpec, owned_keepsakes: &[String]) -> u32 {
    if item.coffee_discountable && owned_keepsakes.iter().any(|k| k == "coffee_corner") {
        (item.price + 1) / 2
    } else {
        item.price
    }
}
