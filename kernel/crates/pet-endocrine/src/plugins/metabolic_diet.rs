use pet_spine::{CommandAction, GlandPlugin, LifecyclePhase, ModulatorSnapshot, OrganismEvent};
use serde::{Deserialize, Serialize};

/// Clinical Gut-Brain Metabolic Axis & Diet Pharmacokinetics Plugin (Endocrine v3.5).
///
/// Grounded in peer-reviewed human metabolic & interoception studies:
/// - **Gibbons et al. (2013) *J Clin Endocrinol Metab* 98(5):E847–E855**:
///   - Fasting baseline: Glucose ~5.0 mmol/L (~90 mg/dL), Total Ghrelin ~550 pg/mL, Active GLP-1 ~21 ng/L.
///   - High-Carbohydrate / Low-Fat meals elicit steeper postprandial glucose & insulin excursions
///     (`F = 32.69, p < 0.001`) followed by faster late-phase glycemic decline.
///   - High-Fat / High-Protein meals elicit significantly stronger Active GLP-1 (`F = 5.10, p < 0.05`)
///     and PYY (`F = 5.23`) elevation, sustaining late satiety (60–180 min; `r = -0.523`).
///   - Total ghrelin tracks subjective hunger closely across early (`r = 0.56–0.67`) and late (`r = 0.51–0.62`) phases.
/// - **Kaduk et al. (2026) *eBioMedicine* Vol. 124 (106035)**:
///   - Interstitial glucose predicts mood (`b = 1.135, p = 0.038`), with **68% mediated through
///     conscious interoceptive metabolic state ratings (`hunger - satiety`, ACME = 0.775, p < 0.001)**,
///     and stronger glucose × metabolic-state coupling in females (`b = 2.678, p = 0.043`).
/// - **Caffeine Pharmacokinetics (Landolt / *Sleep Med Rev* 10.1016/j.smrv.2016.01.006)**:
///   - Competitive A1/A2A adenosine receptor antagonism with ~4h elimination half-life (`14400s`),
///     followed by accumulated adenosine rebound once cleared.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MetabolicDietPlugin {
    /// Blood glucose in mg/dL (~68..148; fasting ~88, healthy postprandial 95..135)
    pub blood_glucose_mg_dl: f32,
    /// Plasma total ghrelin in pg/mL (~190..720; post-meal nadir ~220, fasting peak ~550..680)
    pub ghrelin_pg_ml: f32,
    /// Plasma active GLP-1 in ng/L (~18..72; fasting ~21, high-protein/fat peak ~58..68)
    pub glp1_ng_l: f32,
    /// Pending fast-absorbing carbohydrate stomach/duodenal bolus (arbitrary glycemic units)
    pub carb_bolus: f32,
    /// Pending slow-absorbing protein+fat bolus sustaining GLP-1 & smooth euglycemia
    pub protein_fat_bolus: f32,
    /// Delayed insulin overshoot after high-GI / high-carb bolus (triggers mild postprandial dip)
    pub insulin_tail: f32,
    /// Hours elapsed since last caloric meal (drives gradual fasting ghrelin climb)
    pub hours_since_meal: f32,
    /// Remaining caffeine level (0.0 ..= 1.5; half-life ~4h)
    pub caffeine_level: f32,
    /// Accumulated post-caffeine adenosine rebound debt
    pub caffeine_rebound: f32,
    /// Soothing parasympathetic warmth level from hot cocoa / heat patch / warm milk / ramen (0.0 ..= 1.5)
    pub comfort_warmth: f32,
    /// Pending ATP replenishment applied smoothly to stamina
    pub atp_bolus: f32,
    /// Permanent wishlist keepsake perks synced from wallet
    #[serde(default)]
    pub has_warm_blanket: bool,
    #[serde(default)]
    pub has_coffee_corner: bool,
    #[serde(default)]
    pub has_abyssal_crystal: bool,
}

impl Default for MetabolicDietPlugin {
    fn default() -> Self {
        Self {
            blood_glucose_mg_dl: 94.0,
            ghrelin_pg_ml: 365.0,
            glp1_ng_l: 29.0,
            carb_bolus: 0.0,
            protein_fat_bolus: 0.0,
            insulin_tail: 0.0,
            hours_since_meal: 1.6,
            caffeine_level: 0.0,
            caffeine_rebound: 0.0,
            comfort_warmth: 0.0,
            atp_bolus: 0.0,
            has_warm_blanket: false,
            has_coffee_corner: false,
            has_abyssal_crystal: false,
        }
    }
}

impl MetabolicDietPlugin {
    /// Computes conscious interoceptive metabolic state (`-1.0` comfortably full .. `+1.0` starving)
    /// matching Kaduk et al. (2026) bipolar `(hunger - satiety)` mediation coordinate.
    pub fn compute_interoceptive_hunger(&self) -> f32 {
        let ghrelin_sig = ((self.ghrelin_pg_ml - 360.0) / 260.0).clamp(-0.75, 1.0);
        let glucose_sig = ((90.0 - self.blood_glucose_mg_dl) / 22.0).clamp(-0.65, 0.95);
        let glp1_satiety = ((self.glp1_ng_l - 21.0) / 42.0).clamp(0.0, 1.0);
        (0.54 * ghrelin_sig + 0.42 * glucose_sig - 0.56 * glp1_satiety).clamp(-1.0, 1.0)
    }

    pub fn ingest(&mut self, item_id: &str) {
        match item_id {
            // High-protein & healthy-fat meal (Gibbons 2013 HFLC -> peak sustained GLP-1 + smooth glucose!)
            "salmon_bowl" => {
                self.carb_bolus = (self.carb_bolus + 0.35).min(2.2);
                self.protein_fat_bolus = (self.protein_fat_bolus + 1.35).min(2.4);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 210.0).max(200.0);
                self.glp1_ng_l = (self.glp1_ng_l + 30.0).min(72.0);
                self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl + 11.0).min(126.0);
                self.comfort_warmth = (self.comfort_warmth + 0.45).min(1.5);
                self.atp_bolus = (self.atp_bolus + 28.0).min(36.0);
                self.hours_since_meal = 0.0;
            }
            // Balanced warm ramen with soft-boiled egg (carb + protein + warm soup comfort)
            "ramen_egg" => {
                self.carb_bolus = (self.carb_bolus + 0.78).min(2.2);
                self.protein_fat_bolus = (self.protein_fat_bolus + 0.85).min(2.4);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 200.0).max(205.0);
                self.glp1_ng_l = (self.glp1_ng_l + 22.0).min(68.0);
                self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl + 17.0).min(134.0);
                self.comfort_warmth = (self.comfort_warmth + 0.85).min(1.5);
                self.atp_bolus = (self.atp_bolus + 26.0).min(36.0);
                self.hours_since_meal = 0.0;
            }
            // High-carb low-fat budget staple (Gibbons 2013 HCHO -> steeper glucose/insulin spike, shorter late satiety)
            "white_rice" | "rice" => {
                self.carb_bolus = (self.carb_bolus + 1.15).min(2.2);
                self.protein_fat_bolus = (self.protein_fat_bolus + 0.22).min(2.4);
                self.insulin_tail = (self.insulin_tail + 0.48).min(1.2);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 185.0).max(215.0);
                self.glp1_ng_l = (self.glp1_ng_l + 12.0).min(60.0);
                self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl + 22.0).min(142.0);
                self.comfort_warmth = (self.comfort_warmth + 0.65).min(1.5);
                self.atp_bolus = (self.atp_bolus + 22.0).min(32.0);
                self.hours_since_meal = 0.0;
            }
            // High-GI joyful treat (fast DA/5-HT bump + sharp glucose excursion -> mild later slump)
            "strawberry_cake" | "snack" | "cookie" | "dessert" => {
                self.carb_bolus = (self.carb_bolus + 1.25).min(2.2);
                self.insulin_tail = (self.insulin_tail + 0.72).min(1.4);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 125.0).max(245.0);
                self.glp1_ng_l = (self.glp1_ng_l + 9.0).min(55.0);
                self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl + 26.0).min(146.0);
                self.comfort_warmth = (self.comfort_warmth + 0.40).min(1.5);
                self.atp_bolus = (self.atp_bolus + 15.0).min(26.0);
                self.hours_since_meal = (self.hours_since_meal * 0.45).min(1.0);
            }
            // Warm sea-salt hot cocoa (soothes luteal ALLO withdrawal + gentle Trp/5-HT boost)
            "hot_cocoa" | "cocoa" => {
                self.carb_bolus = (self.carb_bolus + 0.45).min(2.2);
                self.protein_fat_bolus = (self.protein_fat_bolus + 0.25).min(2.4);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 80.0).max(250.0);
                self.glp1_ng_l = (self.glp1_ng_l + 8.0).min(55.0);
                self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl + 11.0).min(130.0);
                self.comfort_warmth = (self.comfort_warmth + 1.05).min(1.5);
                self.atp_bolus = (self.atp_bolus + 10.0).min(24.0);
                self.hours_since_meal = (self.hours_since_meal * 0.65).min(1.5);
            }
            // Low-GI 70% dark chocolate (smooth glucose, premenstrual GABA-A/5-HT comfort, tiny caffeine)
            "dark_chocolate" => {
                self.carb_bolus = (self.carb_bolus + 0.30).min(2.2);
                self.protein_fat_bolus = (self.protein_fat_bolus + 0.40).min(2.4);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 75.0).max(250.0);
                self.glp1_ng_l = (self.glp1_ng_l + 9.0).min(56.0);
                self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl + 8.0).min(122.0);
                self.comfort_warmth = (self.comfort_warmth + 0.85).min(1.5);
                self.atp_bolus = (self.atp_bolus + 10.0).min(22.0);
            }
            // Nocturnal chamomile warm milk (zero caffeine, gentle protein satiety, helps NREM sleep!)
            "warm_milk" | "warm_tea" => {
                self.protein_fat_bolus = (self.protein_fat_bolus + 0.55).min(2.4);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 115.0).max(235.0);
                self.glp1_ng_l = (self.glp1_ng_l + 13.0).min(58.0);
                self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl + 9.0).min(120.0);
                self.comfort_warmth = (self.comfort_warmth + 1.10).min(1.5);
                self.atp_bolus = (self.atp_bolus + 12.0).min(24.0);
                self.hours_since_meal = (self.hours_since_meal * 0.4).min(1.0);
            }
            // Iced Americano (A1/A2A adenosine antagonism, ~4h half-life, slight cortisol bump + rebound)
            "americano_coffee" | "coffee" | "espresso" => {
                self.caffeine_level = (self.caffeine_level + 1.0).min(1.5);
                self.caffeine_rebound = (self.caffeine_rebound + 0.30).min(0.65);
                // Coffee mildly blunts appetite transiently without adding calories
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 35.0).max(260.0);
            }
            // Pure somatic warmth (no calories, strong menstrual & stress relief)
            "heat_patch" | "warm_pack" => {
                self.comfort_warmth = (self.comfort_warmth + 1.30).min(1.5);
            }
            _ => {
                self.comfort_warmth = (self.comfort_warmth + 0.25).min(1.5);
                self.ghrelin_pg_ml = (self.ghrelin_pg_ml - 40.0).max(250.0);
            }
        }
    }

    pub fn set_simulated_hunger(&mut self, hunger: f32) {
        let h = hunger.clamp(0.0, 1.0);
        // 0.0 -> comfortably fed; 1.0 -> genuinely fasting/hungry (glucose ~75 mg/dL, ghrelin ~650 pg/mL, GLP-1 ~19)
        self.carb_bolus = 0.0;
        self.protein_fat_bolus = (1.0 - h) * 0.5;
        self.insulin_tail = 0.0;
        self.blood_glucose_mg_dl = 112.0 - h * 37.0;
        self.ghrelin_pg_ml = 245.0 + h * 405.0;
        self.glp1_ng_l = 48.0 - h * 29.0;
        self.hours_since_meal = 0.5 + h * 5.0;
    }
}

impl GlandPlugin for MetabolicDietPlugin {
    fn id(&self) -> &'static str {
        "metabolic_diet"
    }

    fn tick(&mut self, dt_secs: f32, _now_unix: u64, events: &[OrganismEvent]) {
        for ev in events {
            match ev {
                OrganismEvent::ConsumableFed { item_id } => {
                    self.ingest(item_id);
                }
                OrganismEvent::KeepsakeUnlocked { item_id } => match item_id.as_str() {
                    "warm_blanket" => self.has_warm_blanket = true,
                    "coffee_corner" => self.has_coffee_corner = true,
                    "abyssal_crystal" => self.has_abyssal_crystal = true,
                    _ => {}
                },
                OrganismEvent::Command(CommandAction::SimulateHunger { hunger }) => {
                    self.set_simulated_hunger(*hunger);
                }
                OrganismEvent::MetabolicBill { stamina_spent, .. } => {
                    // Heavy cognitive/tool work gently burns blood glucose & hastens appetite!
                    let gluc_burn = (*stamina_spent * 0.22).min(4.5);
                    self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl - gluc_burn).max(70.0);
                    self.ghrelin_pg_ml = (self.ghrelin_pg_ml + gluc_burn * 3.5).min(720.0);
                }
                _ => {}
            }
        }

        let dt = dt_secs.max(0.0);
        self.hours_since_meal = (self.hours_since_meal + dt / 3600.0).min(12.0);

        // 1. Two-compartment postprandial absorption ODE (Gibbons 2013):
        //    - Fast carb bolus peaks glucose over ~30-45 min (tau ~ 1600s) then triggers insulin_tail dip
        //    - Protein/fat bolus sustains GLP-1 over 60-180 min (tau ~ 5400s) with smooth euglycemia
        let carb_abs = self.carb_bolus * (1.0 - (-dt / 1600.0).exp());
        self.carb_bolus = (self.carb_bolus - carb_abs).max(0.0);

        let pf_abs = self.protein_fat_bolus * (1.0 - (-dt / 5400.0).exp());
        self.protein_fat_bolus = (self.protein_fat_bolus - pf_abs).max(0.0);

        let ins_decay = (-dt / 3200.0).exp();
        self.insulin_tail *= ins_decay;
        if self.insulin_tail < 0.01 {
            self.insulin_tail = 0.0;
        }

        // Baseline fasting glucose drifts gradually from 90 -> ~74 mg/dL over ~5h without food
        let fasting_glucose_target = (91.0 - (self.hours_since_meal - 1.5).max(0.0) * 3.6).clamp(73.0, 91.0);
        let postprandial_drive = carb_abs * 18.0 + pf_abs * 9.0 - self.insulin_tail * 0.0022 * dt;
        let gluc_relax = (1.0 - (-dt / 2600.0).exp()).clamp(0.0, 1.0);
        self.blood_glucose_mg_dl = (self.blood_glucose_mg_dl
            + (fasting_glucose_target - self.blood_glucose_mg_dl) * gluc_relax
            + postprandial_drive)
            .clamp(68.0, 148.0);

        // Active GLP-1 (Gibbons 2013: fasting ~21 ng/L; high-protein/fat sustains high late-phase GLP-1)
        let glp1_target = (20.5 + self.protein_fat_bolus * 32.0 + self.carb_bolus * 11.0).clamp(18.0, 72.0);
        let glp1_alpha = (1.0 - (-dt / 2400.0).exp()).clamp(0.0, 1.0);
        self.glp1_ng_l = (self.glp1_ng_l + (glp1_target - self.glp1_ng_l) * glp1_alpha).clamp(18.0, 72.0);

        // Total Ghrelin (Gibbons 2013: post-meal nadir ~210-250 pg/mL -> rebounds toward 560-660 pg/mL over 3-4h)
        let meal_suppression = (self.protein_fat_bolus * 185.0 + self.carb_bolus * 145.0).min(330.0);
        let fasting_ghrelin = (340.0 + self.hours_since_meal * 62.0).clamp(320.0, 665.0);
        let ghrelin_target = (fasting_ghrelin - meal_suppression).clamp(200.0, 680.0);
        let ghrelin_alpha = (1.0 - (-dt / 3000.0).exp()).clamp(0.0, 1.0);
        self.ghrelin_pg_ml = (self.ghrelin_pg_ml + (ghrelin_target - self.ghrelin_pg_ml) * ghrelin_alpha)
            .clamp(195.0, 720.0);

        // 2. Caffeine half-life ~ 4 hours (14400s; Landolt / SMRV clinical human average)
        let caf_decay = (-dt * (2.0_f32.ln() / 14_400.0)).exp();
        self.caffeine_level *= caf_decay;
        if self.caffeine_level < 0.01 {
            self.caffeine_level = 0.0;
        }
        if self.caffeine_level < 0.28 && self.caffeine_rebound > 0.0 {
            self.caffeine_rebound = (self.caffeine_rebound - 0.00010 * dt).max(0.0);
        }

        // 3. Comfort warmth half-life ~ 75 min (4500s)
        let warm_decay = (-dt * (2.0_f32.ln() / 4500.0)).exp();
        self.comfort_warmth *= warm_decay;
        if self.comfort_warmth < 0.01 {
            self.comfort_warmth = 0.0;
        }

        // 4. ATP bolus absorption
        self.atp_bolus = (self.atp_bolus - 0.08 * dt).max(0.0);
    }

    fn modulate(&self, snapshot: &mut ModulatorSnapshot) {
        let hunger = self.compute_interoceptive_hunger();
        snapshot.blood_glucose_mg_dl = self.blood_glucose_mg_dl;
        snapshot.ghrelin_pg_ml = self.ghrelin_pg_ml;
        snapshot.glp1_ng_l = self.glp1_ng_l;
        snapshot.interoceptive_hunger = hunger;

        snapshot.metabolic_state_label = if hunger >= 0.58 || self.blood_glucose_mg_dl <= 77.0 {
            "低血糖肚子咕咕叫·微饿怒".to_string()
        } else if hunger >= 0.34 {
            "饥饿素爬升·有点想逛小卖部".to_string()
        } else if self.glp1_ng_l >= 42.0 && hunger <= -0.20 {
            "GLP-1 高饱腹·血糖稳稳超踏实".to_string()
        } else if hunger <= -0.18 {
            "刚吃饱暖乎乎·能量充沛".to_string()
        } else if self.insulin_tail >= 0.35 && self.carb_bolus < 0.25 {
            "高碳餐后轻度糖晕·微微犯困".to_string()
        } else {
            "血糖平稳·舒坦不饿".to_string()
        };

        // Keepsake permanent perks (3要):
        if self.has_warm_blanket {
            if snapshot.hormone_phase == "menstrual" || snapshot.p4_withdrawal_index >= 0.30 {
                snapshot.stamina_cap = (snapshot.stamina_cap + 6.0).min(125.0);
                snapshot.irritability = (snapshot.irritability - 0.05).max(0.0);
            }
            snapshot.somatic_tags.push("恒温小毛毯护体".to_string());
        }

        // Kaduk et al. (2026) interoceptive metabolic state -> mood / irritability mediation!
        if !matches!(
            snapshot.lifecycle_phase,
            LifecyclePhase::NremConsolidating | LifecyclePhase::RemDreaming
        ) {
            if hunger >= 0.35 {
                let h_ex = ((hunger - 0.35) / 0.65).clamp(0.0, 1.0);
                snapshot.irritability = (snapshot.irritability + h_ex * 0.22).clamp(0.0, 1.0);
                snapshot.cortisol_stress = (snapshot.cortisol_stress + h_ex * 0.14).clamp(0.0, 1.0);
                if hunger >= 0.58 {
                    snapshot.somatic_tags.push("肚子咕咕叫·低血糖微烦躁".to_string());
                } else {
                    snapshot.somatic_tags.push("有点饿了·惦记小卖部".to_string());
                }
            } else if hunger <= -0.20 {
                snapshot.irritability = (snapshot.irritability - 0.06).max(0.0);
                snapshot.somatic_tags.push("吃饱血糖稳稳的".to_string());
            }
        }

        // High-carb insulin overshoot causes gentle postprandial drowsiness
        if self.insulin_tail >= 0.35 && self.carb_bolus < 0.25 {
            snapshot.sleep_drive = (snapshot.sleep_drive + 0.08 * self.insulin_tail).clamp(0.0, 1.0);
        }

        // Caffeine A2A antagonism & rebound (Landolt / SMRV)
        if self.caffeine_level > 0.15 {
            let suppression = (self.caffeine_level.min(1.0) * 0.40).clamp(0.0, 0.40);
            snapshot.sleep_drive = (snapshot.sleep_drive * (1.0 - suppression)).clamp(0.0, 1.0);
            snapshot.somatic_tags.push("咖啡因提神中".to_string());
        } else if self.caffeine_rebound > 0.05 {
            snapshot.sleep_drive = (snapshot.sleep_drive + self.caffeine_rebound * 0.35).clamp(0.0, 1.0);
            snapshot.somatic_tags.push("咖啡药效退去犯困反跳".to_string());
        }

        // Soothing warmth buffers cortisol, irritability & menstrual discomfort
        if self.comfort_warmth > 0.15 {
            let soothe = (self.comfort_warmth.min(1.0) * 0.45).clamp(0.0, 0.45);
            snapshot.irritability = (snapshot.irritability - soothe).clamp(0.0, 1.0);
            snapshot.cortisol_stress = (snapshot.cortisol_stress - soothe * 0.5).clamp(0.0, 1.0);
            snapshot.somatic_tags.retain(|t| t != "小腹坠胀微倦");
            snapshot.somatic_tags.push("暖呼呼被安抚了".to_string());
        }

        if self.atp_bolus > 0.5 {
            snapshot.stamina = (snapshot.stamina + self.atp_bolus * 0.55).min(snapshot.stamina_cap);
        }
    }

    fn export_state(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    fn import_state(&mut self, state: serde_json::Value) {
        if let Ok(parsed) = serde_json::from_value::<Self>(state) {
            *self = parsed;
        }
    }
}
