use pet_spine::{
    effective_item_price, find_shop_item, LifecyclePhase, ModulatorSnapshot, ShopItemSpec,
    ShopReceipt, SHOP_CATALOG,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Persistent personal allowance wallet & autonomous shop decision engine for DaFeiYu (`1A` + `2A` + `3要`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ShopWalletState {
    #[serde(default = "default_starter_coins")]
    pub shell_coins: u32,
    #[serde(default)]
    pub total_coins_earned: u32,
    #[serde(default)]
    pub total_tips_received: u32,
    #[serde(default)]
    pub owned_keepsakes: Vec<String>,
    #[serde(default)]
    pub recent_purchases: Vec<ShopReceipt>,
    #[serde(default)]
    pub tipped_message_ids: Vec<String>,
    #[serde(default)]
    pub last_auto_buy_unix: u64,
    #[serde(default)]
    pub last_beg_unix: u64,
    #[serde(default)]
    pub last_tip_unix: u64,
    #[serde(default)]
    pub consecutive_begs_without_tip: u32,
}

fn default_starter_coins() -> u32 {
    20
}

impl Default for ShopWalletState {
    fn default() -> Self {
        Self {
            shell_coins: default_starter_coins(),
            total_coins_earned: 0,
            total_tips_received: 0,
            owned_keepsakes: Vec::new(),
            recent_purchases: Vec::new(),
            tipped_message_ids: Vec::new(),
            last_auto_buy_unix: 0,
            last_beg_unix: 0,
            last_tip_unix: 0,
            consecutive_begs_without_tip: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CravingAssessment {
    pub item: Option<&'static ShopItemSpec>,
    pub effective_price: u32,
    pub reason: String,
    pub urgent_hungry: bool,
    pub hungry_begging_active: bool,
}

#[derive(Clone, Debug)]
pub enum AutonomousShopAction {
    None,
    AutoBuy {
        item: &'static ShopItemSpec,
        reason: String,
    },
    BegForCoins {
        target_item: &'static ShopItemSpec,
        needed_price: u32,
        reason: String,
    },
}

#[derive(Clone, Debug)]
pub struct TipResult {
    pub accepted: bool,
    pub amount_added: u32,
    pub new_balance: u32,
}

pub struct ShopWallet {
    path: PathBuf,
    pub state: ShopWalletState,
    tipped_set: HashSet<String>,
}

impl ShopWallet {
    pub fn load_or_default(path: PathBuf) -> Self {
        let state = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<ShopWalletState>(&raw).ok())
            .unwrap_or_default();
        let tipped_set = state.tipped_message_ids.iter().cloned().collect();
        let wallet = Self {
            path,
            state,
            tipped_set,
        };
        let _ = wallet.save();
        wallet
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(&self.state).unwrap_or_default();
        std::fs::write(&tmp, bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Credits Shell Coins when host clicks the `🐚 投币` button under a message (`1A`: once per message_id).
    pub fn apply_tip(&mut self, amount: u32, message_id: &str, now_unix: u64) -> TipResult {
        let clean_amt = amount.clamp(1, 100);
        if !message_id.is_empty() && self.tipped_set.contains(message_id) {
            return TipResult {
                accepted: false,
                amount_added: 0,
                new_balance: self.state.shell_coins,
            };
        }
        if !message_id.is_empty() {
            self.tipped_set.insert(message_id.to_string());
            self.state.tipped_message_ids.push(message_id.to_string());
            if self.state.tipped_message_ids.len() > 500 {
                let drop_n = self.state.tipped_message_ids.len() - 500;
                for old in self.state.tipped_message_ids.drain(0..drop_n) {
                    self.tipped_set.remove(&old);
                }
            }
        }
        self.state.shell_coins = self.state.shell_coins.saturating_add(clean_amt);
        self.state.total_coins_earned = self.state.total_coins_earned.saturating_add(clean_amt);
        self.state.total_tips_received = self.state.total_tips_received.saturating_add(1);
        self.state.last_tip_unix = now_unix;
        // Clear beg cooldown so if she's still broke later she can naturally ask again,
        // and allow rapid joyous autonomous meal purchase right after receiving host's tip!
        self.state.last_beg_unix = 0;
        self.state.consecutive_begs_without_tip = 0;
        let _ = self.save();
        TipResult {
            accepted: true,
            amount_added: clean_amt,
            new_balance: self.state.shell_coins,
        }
    }

    /// Strictly spends DaFeiYu's own Shell Coins to buy a consumable or permanent wishlist keepsake (`2A`).
    pub fn purchase(
        &mut self,
        item_id: &str,
        autonomous: bool,
        reason: String,
        now_unix: u64,
    ) -> Result<(ShopReceipt, &'static ShopItemSpec), String> {
        let Some(spec) = find_shop_item(item_id) else {
            return Err(format!("小卖部里没有编号 `{item_id}` 的商品呢~"));
        };
        if spec.is_keepsake && self.state.owned_keepsakes.iter().any(|k| k == spec.id) {
            return Err(format!("「{} {}」我已经拥有啦，不用重复买哦！", spec.emoji, spec.name));
        }
        let price = effective_item_price(spec, &self.state.owned_keepsakes);
        if self.state.shell_coins < price {
            return Err(format!(
                "小钱包只有 {} 枚贝壳币，还买不起 {} {}（需要 {} 🐚）呢…要不要点回复下面的 🐚 投币帮我攒攒呀 🥺",
                self.state.shell_coins, spec.emoji, spec.name, price
            ));
        }
        self.state.shell_coins -= price;
        if spec.is_keepsake {
            self.state.owned_keepsakes.push(spec.id.to_string());
        }
        if autonomous {
            self.state.last_auto_buy_unix = now_unix;
        }
        self.state.consecutive_begs_without_tip = 0;
        let receipt = ShopReceipt {
            item_id: spec.id.to_string(),
            item_name: spec.name.to_string(),
            emoji: spec.emoji.to_string(),
            price_paid: price,
            ts_unix: now_unix,
            autonomous,
            reason,
        };
        self.state.recent_purchases.insert(0, receipt.clone());
        if self.state.recent_purchases.len() > 24 {
            self.state.recent_purchases.truncate(24);
        }
        let _ = self.save();
        Ok((receipt, spec))
    }

    pub fn next_unowned_keepsake(&self) -> Option<&'static ShopItemSpec> {
        SHOP_CATALOG
            .iter()
            .find(|it| it.is_keepsake && !self.state.owned_keepsakes.iter().any(|k| k == it.id))
    }

    /// Evaluates what DaFeiYu physiologically craves right now based on Kaduk (2026), Gibbons (2013),
    /// Hantsoo (2020), and Sleep/Cardiac state (respecting sleep stages & nocturnal melatonin!).
    pub fn assess_craving(&self, snap: &ModulatorSnapshot) -> CravingAssessment {
        let sleeping = matches!(
            snap.lifecycle_phase,
            LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
        ) || matches!(snap.sleep_stage.as_str(), "N1" | "N2" | "N3" | "REM");

        if sleeping {
            return CravingAssessment {
                item: None,
                effective_price: 0,
                reason: "正在睡觉修复体力与记忆中，醒来再逛小卖部~".to_string(),
                urgent_hungry: false,
                hungry_begging_active: false,
            };
        }

        let is_late_night = snap.melatonin_pg_ml >= 20.0
            || snap.circadian_local_hour >= 22.0
            || snap.circadian_local_hour < 6.0;
        let coins = self.state.shell_coins;

        // Priority 1: Genuine gut-brain hunger (Kaduk 2026 low glucose / Gibbons 2013 rising ghrelin)
        let hungry = snap.interoceptive_hunger >= 0.36
            || snap.blood_glucose_mg_dl <= 81.0
            || snap.ghrelin_pg_ml >= 520.0;
        if hungry {
            let preferred = if is_late_night {
                if coins >= 10 {
                    find_shop_item("warm_milk")
                } else {
                    find_shop_item("white_rice")
                }
            } else if coins >= 25 && (snap.interoceptive_hunger >= 0.45 || snap.ghrelin_pg_ml >= 540.0) {
                find_shop_item("salmon_bowl")
            } else if coins >= 20 {
                find_shop_item("ramen_egg")
            } else {
                find_shop_item("white_rice")
            };
            if let Some(spec) = preferred {
                let price = effective_item_price(spec, &self.state.owned_keepsakes);
                let broke = coins < price;
                let reason = if broke {
                    format!(
                        "血糖降到 {:.0} mg/dL、饥饿素 {:.0} pg/mL，饿得想买 {}{} ({}🐚)，但钱包只剩 {} 🐚",
                        snap.blood_glucose_mg_dl, snap.ghrelin_pg_ml, spec.emoji, spec.name, price, coins
                    )
                } else if spec.id == "salmon_bowl" {
                    format!(
                        "肚子真饿了（血糖 {:.0} · 饥饿素 {:.0}），挑高蛋白高 GLP-1 的 {}{} 稳稳顶饱",
                        snap.blood_glucose_mg_dl, snap.ghrelin_pg_ml, spec.emoji, spec.name
                    )
                } else if spec.id == "warm_milk" {
                    format!(
                        "夜里褪黑素上来了又有点饿，买杯零咖啡因 {}{} 暖胃助眠不失眠",
                        spec.emoji, spec.name
                    )
                } else {
                    format!(
                        "血糖 {:.0} mg/dL 有点低、肚子咕咕叫，买份 {}{} 补充能量",
                        snap.blood_glucose_mg_dl, spec.emoji, spec.name
                    )
                };
                return CravingAssessment {
                    item: Some(spec),
                    effective_price: price,
                    reason,
                    urgent_hungry: true,
                    hungry_begging_active: broke,
                };
            }
        }

        // Priority 2: Premenstrual ALLO/GABA-A withdrawal (Hantsoo 2020), menstrual discomfort, or acute stress
        let needs_comfort = (snap.p4_withdrawal_index >= 0.35
            || snap.gaba_a_receptor_mismatch >= 0.30
            || snap.hormone_phase == "menstrual"
            || snap.cortisol_stress >= 0.48)
            && !snap.somatic_tags.iter().any(|t| t.contains("暖呼呼"));
        if needs_comfort {
            let spec = if snap.hormone_phase == "menstrual" {
                find_shop_item("heat_patch").or_else(|| find_shop_item("hot_cocoa"))
            } else if snap.p4_withdrawal_index >= 0.35 && coins >= 14 {
                find_shop_item("dark_chocolate")
            } else {
                find_shop_item("hot_cocoa")
            };
            if let Some(spec) = spec {
                let price = effective_item_price(spec, &self.state.owned_keepsakes);
                let broke = coins < price;
                let reason = if snap.hormone_phase == "menstrual" {
                    format!("行经期小腹微倦，想买 {}{} 暖呼呼安抚一下", spec.emoji, spec.name)
                } else if snap.p4_withdrawal_index >= 0.35 {
                    format!("黄体末期 ALLO 撤退、GABA-A 缓冲偏低，超馋 {}{} 缓一缓", spec.emoji, spec.name)
                } else {
                    format!("皮质醇有点紧绷，想喝/用 {}{} 降压放松", spec.emoji, spec.name)
                };
                return CravingAssessment {
                    item: Some(spec),
                    effective_price: price,
                    reason,
                    urgent_hungry: snap.hormone_phase == "menstrual" || snap.p4_withdrawal_index >= 0.42,
                    hungry_begging_active: broke,
                };
            }
        }

        // Priority 3: Daytime sleepiness -> iced americano (strictly avoided at night to protect Sleep Architecture!)
        let daytime_sleepy = !is_late_night
            && snap.circadian_local_hour >= 8.0
            && snap.circadian_local_hour <= 17.5
            && snap.sleep_drive >= 0.56
            && !snap.somatic_tags.iter().any(|t| t.contains("咖啡因"));
        if daytime_sleepy {
            if let Some(spec) = find_shop_item("americano_coffee") {
                let price = effective_item_price(spec, &self.state.owned_keepsakes);
                return CravingAssessment {
                    item: Some(spec),
                    effective_price: price,
                    reason: format!("白天困意有点上来（{:.0}%），想买杯 {}{} 拮抗腺苷提神", snap.sleep_drive * 100.0, spec.emoji, spec.name),
                    urgent_hungry: false,
                    hungry_begging_active: false,
                };
            }
        }

        // Priority 4: Wishlist Keepsakes (`3要` — she quietly saves up and buys them once she has price + 20 🐚 meal buffer!)
        if let Some(ks) = self.next_unowned_keepsake() {
            let price = effective_item_price(ks, &self.state.owned_keepsakes);
            if coins >= price + 20 && snap.interoceptive_hunger < 0.25 {
                return CravingAssessment {
                    item: Some(ks),
                    effective_price: price,
                    reason: format!("攒够贝壳币还留了吃饭钱！终于能买心愿单里的 {}{} 啦 ✨", ks.emoji, ks.name),
                    urgent_hungry: false,
                    hungry_begging_active: false,
                };
            }
            return CravingAssessment {
                item: Some(ks),
                effective_price: price,
                reason: format!("肚子不饿，正在悄悄攒贝壳币想买心愿小物 {}{}（{}/{} 🐚）", ks.emoji, ks.name, coins, price),
                urgent_hungry: false,
                hungry_begging_active: false,
            };
        }

        // Priority 5: All keepsakes owned & flush with coins & happy -> occasional strawberry cake treat!
        if coins >= 55 && snap.dopamine_seeking >= 0.74 && snap.interoceptive_hunger > -0.15 {
            if let Some(spec) = find_shop_item("strawberry_cake") {
                let price = effective_item_price(spec, &self.state.owned_keepsakes);
                return CravingAssessment {
                    item: Some(spec),
                    effective_price: price,
                    reason: "心情超好贝壳币也充裕，想奖励自己一块草莓奶油小蛋糕 🍰".to_string(),
                    urgent_hungry: false,
                    hungry_begging_active: false,
                };
            }
        }

        CravingAssessment {
            item: None,
            effective_price: 0,
            reason: "血糖平稳舒坦，小钱包里的贝壳币先好好收着~".to_string(),
            urgent_hungry: false,
            hungry_begging_active: false,
        }
    }

    /// Decides on the 1Hz tick whether DaFeiYu should autonomously buy from the shop OR beg host for Shell Coins.
    pub fn decide_tick_action(&self, snap: &ModulatorSnapshot, now_unix: u64) -> AutonomousShopAction {
        let assess = self.assess_craving(snap);
        let Some(spec) = assess.item else {
            return AutonomousShopAction::None;
        };

        let coins = self.state.shell_coins;
        let price = assess.effective_price;

        // Just received a tip within last 60s while hungry -> let her buy within ~3s for instant joyous feedback!
        let freshly_tipped = self.state.last_tip_unix > 0
            && now_unix.saturating_sub(self.state.last_tip_unix) <= 60
            && now_unix.saturating_sub(self.state.last_tip_unix) >= 2;
        let buy_cooldown = if freshly_tipped && assess.urgent_hungry {
            5
        } else if spec.is_keepsake {
            45
        } else {
            150
        };

        if coins >= price {
            // For keepsakes, require the meal safety buffer (+20 🐚) so she doesn't starve right after buying a keepsake!
            if spec.is_keepsake && coins < price + 20 {
                return AutonomousShopAction::None;
            }
            if now_unix.saturating_sub(self.state.last_auto_buy_unix) >= buy_cooldown {
                return AutonomousShopAction::AutoBuy {
                    item: spec,
                    reason: assess.reason,
                };
            }
            return AutonomousShopAction::None;
        }

        // Broke & urgently hungry or strongly craving menstrual/luteal comfort -> proactively ask host for Shell Coins,
        // with respectful exponential backoff if host is away so she never spams repeated begging lines!
        if assess.hungry_begging_active && assess.urgent_hungry {
            let beg_cooldown: u64 = match self.state.consecutive_begs_without_tip {
                0 => 720,  // 12 min
                1 => 1800, // 30 min
                2 => 3600, // 60 min
                _ => 7200, // 2h gentle quiet backoff while host is away
            };
            if self.state.last_beg_unix == 0
                || now_unix.saturating_sub(self.state.last_beg_unix) >= beg_cooldown
            {
                return AutonomousShopAction::BegForCoins {
                    target_item: spec,
                    needed_price: price,
                    reason: assess.reason,
                };
            }
        }

        AutonomousShopAction::None
    }

    pub fn mark_begged(&mut self, now_unix: u64) {
        self.state.last_beg_unix = now_unix;
        self.state.consecutive_begs_without_tip =
            self.state.consecutive_begs_without_tip.saturating_add(1);
        let _ = self.save();
    }

    /// Overlays live wallet & craving telemetry onto `ModulatorSnapshot` before broadcasting to blackboard & shell.
    pub fn apply_to_snapshot(&self, snap: &mut ModulatorSnapshot) {
        let assess = self.assess_craving(snap);
        snap.shell_coins = self.state.shell_coins;
        snap.total_coins_earned = self.state.total_coins_earned;
        snap.total_tips_received = self.state.total_tips_received;
        snap.owned_keepsakes = self.state.owned_keepsakes.clone();
        snap.recent_purchases = self.state.recent_purchases.clone();
        snap.current_craving_item = assess.item.map(|it| it.id.to_string());
        snap.current_craving_reason = assess.reason;
        snap.hungry_begging_active = assess.hungry_begging_active;
        if assess.hungry_begging_active && !snap.somatic_tags.iter().any(|t| t.contains("钱包空空")) {
            snap.somatic_tags.push("钱包空空买不起吃的·想找主人要贝壳币".to_string());
        }
    }
}
