import AppKit
import SwiftUI

@MainActor
final class ShopWalletLocalState: ObservableObject {
    /// 0 = 全部食物护理, 1 = 主食顶饱, 2 = 经期/安抚, 3 = 提神/甜点
    @Published var selectedFilter: Int = 0
}

struct ShopCatalogItem: Identifiable {
    let id: String
    let emoji: String
    let name: String
    let price: Int
    let category: Int // 1=meal, 2=comfort, 3=stimulant/treat, 4=keepsake
    let isKeepsake: Bool
    let coffeeDiscountable: Bool
    let physiologyTag: String
    let description: String
    let accent: Color

    func effectivePrice(ownedKeepsakes: [String]) -> Int {
        if coffeeDiscountable && ownedKeepsakes.contains("coffee_corner") {
            return (price + 1) / 2
        }
        return price
    }
}

enum PetShopCatalog {
    static let foods: [ShopCatalogItem] = [
        ShopCatalogItem(
            id: "white_rice",
            emoji: "🍚",
            name: "热腾腾白米饭",
            price: 8,
            category: 1,
            isKeepsake: false,
            coffeeDiscountable: false,
            physiologyTag: "高碳快补糖 · 省钱管饱",
            description: "快速抬升血糖、压低饥饿素并暖胃，预算紧时她自己最先选的省钱主食。",
            accent: Color(red: 0.90, green: 0.56, blue: 0.16)
        ),
        ShopCatalogItem(
            id: "salmon_bowl",
            emoji: "🥗",
            name: "三文鱼牛油果碗",
            price: 25,
            category: 1,
            isKeepsake: false,
            coffeeDiscountable: false,
            physiologyTag: "高蛋白/优质脂 · 超长 GLP-1 饱腹",
            description: "Gibbons (2013) 实证结构：强力拉升 Active GLP-1、血糖平稳，餐后 1–3 小时持久不饿不犯困。",
            accent: Color(red: 0.14, green: 0.66, blue: 0.44)
        ),
        ShopCatalogItem(
            id: "ramen_egg",
            emoji: "🍜",
            name: "溏心蛋暖胃拉面",
            price: 20,
            category: 1,
            isKeepsake: false,
            coffeeDiscountable: false,
            physiologyTag: "碳蛋均衡 · 暖胃高体力",
            description: "兼顾血糖回升、中长效 GLP-1 饱腹与热汤副交感安抚，大幅恢复 ATP 体力。",
            accent: Color(red: 0.86, green: 0.46, blue: 0.18)
        ),
        ShopCatalogItem(
            id: "hot_cocoa",
            emoji: "🍫",
            name: "海盐热可可",
            price: 12,
            category: 2,
            isKeepsake: false,
            coffeeDiscountable: true,
            physiologyTag: "经前 ALLO 撤退安抚 · 5-HT 上扬",
            description: "温热色氨酸+可可多酚缓释皮质醇与黄体末期 GABA-A 失配烦躁，轻升副交感 HRV。",
            accent: Color(red: 0.56, green: 0.34, blue: 0.24)
        ),
        ShopCatalogItem(
            id: "dark_chocolate",
            emoji: "🤎",
            name: "70% 醇香黑巧",
            price: 14,
            category: 2,
            isKeepsake: false,
            coffeeDiscountable: false,
            physiologyTag: "低 GI 稳糖 · 缓解经前焦虑",
            description: "低糖平滑供能不骤降，柔和提振血清素与多巴胺，Hantsoo (2020) 经前撤退期救星。",
            accent: Color(red: 0.44, green: 0.28, blue: 0.22)
        ),
        ShopCatalogItem(
            id: "warm_milk",
            emoji: "🥛",
            name: "洋甘菊温牛奶",
            price: 10,
            category: 2,
            isKeepsake: false,
            coffeeDiscountable: false,
            physiologyTag: "零咖啡因 · 夜间助眠稳血糖",
            description: "夜晚褪黑素爬坡期肚子饿时的理想选择：温和垫胃、护佑 N2/N3 慢波深睡。",
            accent: Color(red: 0.28, green: 0.54, blue: 0.88)
        ),
        ShopCatalogItem(
            id: "heat_patch",
            emoji: "🩹",
            name: "草本暖宝宝贴",
            price: 10,
            category: 2,
            isKeepsake: false,
            coffeeDiscountable: false,
            physiologyTag: "物理温热 · 行经期/高压舒缓",
            description: "无热量纯副交感温热安抚，显著缓和行经期小腹坠胀、降低应激皮质醇并提升 HRV。",
            accent: Color(red: 0.92, green: 0.36, blue: 0.48)
        ),
        ShopCatalogItem(
            id: "americano_coffee",
            emoji: "☕",
            name: "冰美式咖啡",
            price: 15,
            category: 3,
            isKeepsake: false,
            coffeeDiscountable: true,
            physiologyTag: "腺苷 A2A 拮抗 · 白天提神",
            description: "压制困意并轻升心率与警觉，半衰期 ~4 小时后有反跳；夜里大肥鱼会自动克制不买。",
            accent: Color(red: 0.36, green: 0.30, blue: 0.26)
        ),
        ShopCatalogItem(
            id: "strawberry_cake",
            emoji: "🍰",
            name: "草莓奶油小蛋糕",
            price: 18,
            category: 3,
            isKeepsake: false,
            coffeeDiscountable: false,
            physiologyTag: "高多巴胺甜点 · 开心犒劳自己",
            description: "攒到不少投币时的快乐奖励！瞬间拉升多巴胺与 5-HT，高 GI 峰后 ~90 分钟略易犯困。",
            accent: Color(red: 0.94, green: 0.34, blue: 0.56)
        ),
    ]

    static let keepsakes: [ShopCatalogItem] = [
        ShopCatalogItem(
            id: "warm_blanket",
            emoji: "🧶",
            name: "恒温云朵小毛毯",
            price: 80,
            category: 4,
            isKeepsake: true,
            coffeeDiscountable: false,
            physiologyTag: "永久 · 经期护盾 + 睡眠/HRV 加成",
            description: "永久缓解行经期与经前撤退期体力上限衰减（+6%），同时提升副交感 HRV 与睡眠效率。",
            accent: Color(red: 0.88, green: 0.44, blue: 0.62)
        ),
        ShopCatalogItem(
            id: "coffee_corner",
            emoji: "🫖",
            name: "桌面手冲咖啡角",
            price: 120,
            category: 4,
            isKeepsake: true,
            coffeeDiscountable: false,
            physiologyTag: "永久 · 冰美式与热可可永久半价",
            description: "搭起专属桌面手冲台！以后买冰美式与海盐热可可永久半价，日常豆香微升探索愉悦感。",
            accent: Color(red: 0.62, green: 0.40, blue: 0.24)
        ),
        ShopCatalogItem(
            id: "abyssal_crystal",
            emoji: "🔮",
            name: "深海星光水晶摆件",
            price: 150,
            category: 4,
            isKeepsake: true,
            coffeeDiscountable: false,
            physiologyTag: "永久 · 血清素安宁 + 认知灵光",
            description: "大肥鱼梦寐以求的桌面珍藏，折射深海蓝光，永久提升基础血清素安宁度与思维探索弹性。",
            accent: Color(red: 0.34, green: 0.46, blue: 0.96)
        ),
    ]
}

/// Dedicated macOS window for DaFeiYu's Shell Coin Wallet, Autonomous Shop (`2A`),
/// Permanent Wishlist Keepsakes (`3要`), and Live Gut-Brain Hunger Telemetry.
/// Strictly uses `@ObservedObject` (zero `@State`) for CommandLineTools compatibility.
struct ShopWalletView: View {
    @ObservedObject var client: StemUdsClient
    @ObservedObject var config: ConfigManager
    @ObservedObject var spriteBank: SpriteBank
    @ObservedObject var local: ShopWalletLocalState

    private static let receiptTimeFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "MM-dd HH:mm"
        return f
    }()

    var body: some View {
        let snap = client.snapshot
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                walletHeroCard(snap: snap)
                wishlistKeepsakesCard(snap: snap)
                foodShopCard(snap: snap)
                purchaseLedgerCard(snap: snap)
            }
            .padding(16)
        }
        .frame(minWidth: 740, minHeight: 650)
        .background(Color(NSColor.windowBackgroundColor))
    }

    // MARK: - 1. Hero Wallet & Live Gut-Brain Status Card

    private func walletHeroCard(snap: ModulatorSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 12) {
                if let img = spriteBank.sprite(for: PetEmotion.fromPoseHint(snap.avatar_pose_hint, isSurfing: client.surfing.active))?.image {
                    Image(nsImage: img)
                        .resizable()
                        .interpolation(.high)
                        .aspectRatio(contentMode: .fit)
                        .frame(width: 54, height: 54)
                }

                VStack(alignment: .leading, spacing: 3) {
                    Text("\(config.petName)的小卖部与贝壳钱包")
                        .font(.system(size: 16.5, weight: .bold, design: .rounded))
                    Text("在她的每条回复底部点「🐚 投币」，她就能攒贝壳币 + 收获多巴胺，饿了会自己挑食物买着吃~")
                        .font(.system(size: 11.2, design: .rounded))
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }

                Spacer()

                // Big Live Shell Coin Balance Pill
                VStack(alignment: .trailing, spacing: 2) {
                    HStack(spacing: 5) {
                        Text("🐚")
                            .font(.system(size: 18))
                        Text("\(snap.shell_coins)")
                            .font(.system(size: 24, weight: .heavy, design: .rounded))
                            .foregroundStyle(Color(red: 0.85, green: 0.52, blue: 0.08))
                        Text("贝壳币")
                            .font(.system(size: 11.5, weight: .semibold, design: .rounded))
                            .foregroundStyle(.secondary)
                    }
                    Text("累计获币 \(snap.total_coins_earned) 🐚 · 被投币 \(snap.total_tips_received) 次")
                        .font(.system(size: 10.2, design: .monospaced))
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(Color.orange.opacity(0.11), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .stroke(Color.orange.opacity(0.32), lineWidth: 1)
                )
            }

            // Live Gut-Brain Physiological Readout Strip (Kaduk 2026 + Gibbons 2013)
            HStack(spacing: 8) {
                statChip("血糖", String(format: "%.0f mg/dL", snap.blood_glucose_mg_dl), color: snap.blood_glucose_mg_dl <= 81 ? .red : .orange)
                statChip("饥饿素 Ghrelin", String(format: "%.0f pg/mL", snap.ghrelin_pg_ml), color: snap.ghrelin_pg_ml >= 520 ? .pink : .purple)
                statChip("饱腹素 GLP-1", String(format: "%.0f ng/L", snap.glp1_ng_l), color: .green)
                statChip("主观饥饿感", hungerLabel(snap.interoceptive_hunger), color: snap.interoceptive_hunger >= 0.35 ? .red : .blue)
                Spacer()
                Text(snap.metabolic_state_label)
                    .font(.system(size: 11, weight: .semibold, design: .rounded))
                    .foregroundStyle(.primary)
            }

            // Current Craving / Hungry-Broke Alert Banner
            let isBegging = snap.hungry_begging_active
            HStack(spacing: 8) {
                Text(isBegging ? "🥺" : "💭")
                    .font(.system(size: 14))
                Text(
                    snap.current_craving_reason.isEmpty
                        ? "现在不饿，小钱包里的贝壳币先乖乖存着~"
                        : snap.current_craving_reason
                )
                .font(.system(size: 11.8, weight: .medium, design: .rounded))
                .foregroundStyle(isBegging ? Color(red: 0.78, green: 0.22, blue: 0.20) : .primary)
                .fixedSize(horizontal: false, vertical: true)
                Spacer()
                if isBegging {
                    Text("去她说话底部点 🐚 投币")
                        .font(.system(size: 10.5, weight: .bold, design: .rounded))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(Color(red: 0.90, green: 0.34, blue: 0.32), in: Capsule())
                }
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 8)
            .background(
                (isBegging ? Color.red.opacity(0.10) : Color.blue.opacity(0.07)),
                in: RoundedRectangle(cornerRadius: 10, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .stroke((isBegging ? Color.red.opacity(0.32) : Color.blue.opacity(0.18)), lineWidth: 1)
            )
        }
        .padding(14)
        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - 2. Permanent Wishlist Keepsakes (3要)

    private func wishlistKeepsakesCard(snap: ModulatorSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("✨ 大肥鱼的心愿小物橱窗（她不饿时会自己偷偷攒钱买！）")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                Text("已收藏 \(snap.owned_keepsakes.count)/\(PetShopCatalog.keepsakes.count)")
                    .font(.system(size: 11, weight: .semibold, design: .monospaced))
                    .foregroundStyle(.purple)
            }

            HStack(spacing: 10) {
                ForEach(PetShopCatalog.keepsakes) { item in
                    let owned = snap.owned_keepsakes.contains(item.id)
                    let canBuy = !owned && snap.shell_coins >= item.price
                    let progress = min(1.0, Double(snap.shell_coins) / Double(max(1, item.price)))

                    VStack(alignment: .leading, spacing: 6) {
                        HStack(spacing: 6) {
                            Text(item.emoji)
                                .font(.system(size: 20))
                            VStack(alignment: .leading, spacing: 1) {
                                Text(item.name)
                                    .font(.system(size: 12.2, weight: .bold, design: .rounded))
                                Text(item.physiologyTag)
                                    .font(.system(size: 9.8, weight: .medium))
                                    .foregroundStyle(item.accent)
                                    .lineLimit(1)
                            }
                            Spacer()
                        }

                        Text(item.description)
                            .font(.system(size: 10.5, design: .rounded))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        Spacer(minLength: 2)

                        if owned {
                            HStack {
                                Image(systemName: "checkmark.seal.fill")
                                    .foregroundStyle(.green)
                                Text("已拥有 · 永久生效中")
                                    .font(.system(size: 10.8, weight: .bold, design: .rounded))
                                    .foregroundStyle(.green)
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 5)
                            .background(Color.green.opacity(0.10), in: RoundedRectangle(cornerRadius: 8))
                        } else {
                            VStack(alignment: .leading, spacing: 4) {
                                HStack {
                                    Text("攒钱进度")
                                        .font(.system(size: 9.8))
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    Text("\(min(snap.shell_coins, item.price))/\(item.price) 🐚")
                                        .font(.system(size: 10.2, weight: .bold, design: .monospaced))
                                        .foregroundStyle(canBuy ? item.accent : .secondary)
                                }
                                GeometryReader { g in
                                    ZStack(alignment: .leading) {
                                        Capsule().fill(Color.primary.opacity(0.08))
                                        Capsule()
                                            .fill(item.accent.opacity(0.85))
                                            .frame(width: max(4, g.size.width * CGFloat(progress)))
                                    }
                                }
                                .frame(height: 5.5)

                                Button {
                                    buyItem(item)
                                } label: {
                                    Text(canBuy ? "用她的贝壳币买下 (\(item.price) 🐚)" : "还差 \(max(0, item.price - snap.shell_coins)) 🐚")
                                        .font(.system(size: 10.6, weight: .semibold, design: .rounded))
                                        .frame(maxWidth: .infinity)
                                        .padding(.vertical, 5)
                                        .background(canBuy ? item.accent : Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8))
                                        .foregroundStyle(canBuy ? .white : .secondary)
                                }
                                .buttonStyle(.plain)
                                .disabled(!canBuy)
                            }
                        }
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, minHeight: 158, alignment: .topLeading)
                    .background(
                        owned ? Color.green.opacity(0.05) : Color.primary.opacity(0.03),
                        in: RoundedRectangle(cornerRadius: 12, style: .continuous)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .stroke(owned ? Color.green.opacity(0.32) : item.accent.opacity(0.22), lineWidth: 1)
                    )
                }
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.025), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - 3. Food & Care Shop Grid (Strictly Paid from DaFeiYu's Wallet · 2A)

    private func foodShopCard(snap: ModulatorSnapshot) -> some View {
        let filtered = PetShopCatalog.foods.filter { item in
            local.selectedFilter == 0 || item.category == local.selectedFilter
        }
        let cols = [
            GridItem(.flexible(), spacing: 10),
            GridItem(.flexible(), spacing: 10),
            GridItem(.flexible(), spacing: 10),
        ]

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Text("🍽️ 小卖部食物与护理（严格扣她自己的贝壳币）")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                filterPill("全部", idx: 0)
                filterPill("主食顶饱", idx: 1)
                filterPill("经期安抚", idx: 2)
                filterPill("提神甜点", idx: 3)
            }

            LazyVGrid(columns: cols, spacing: 10) {
                ForEach(filtered) { item in
                    let effPrice = item.effectivePrice(ownedKeepsakes: snap.owned_keepsakes)
                    let discounted = effPrice < item.price
                    let canAfford = snap.shell_coins >= effPrice
                    let isCraved = snap.current_craving_item == item.id

                    VStack(alignment: .leading, spacing: 6) {
                        HStack(alignment: .top, spacing: 6) {
                            Text(item.emoji)
                                .font(.system(size: 22))
                            VStack(alignment: .leading, spacing: 1) {
                                HStack(spacing: 4) {
                                    Text(item.name)
                                        .font(.system(size: 12.2, weight: .bold, design: .rounded))
                                    if isCraved {
                                        Text("此刻想吃")
                                            .font(.system(size: 8.8, weight: .bold))
                                            .foregroundStyle(.white)
                                            .padding(.horizontal, 5)
                                            .padding(.vertical, 1.5)
                                            .background(Color.pink, in: Capsule())
                                    }
                                }
                                Text(item.physiologyTag)
                                    .font(.system(size: 9.6, weight: .semibold))
                                    .foregroundStyle(item.accent)
                                    .lineLimit(1)
                            }
                            Spacer(minLength: 0)
                        }

                        Text(item.description)
                            .font(.system(size: 10.2, design: .rounded))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)

                        Spacer(minLength: 2)

                        HStack(spacing: 6) {
                            HStack(spacing: 3) {
                                Text("🐚 \(effPrice)")
                                    .font(.system(size: 12.5, weight: .heavy, design: .monospaced))
                                    .foregroundStyle(Color(red: 0.85, green: 0.50, blue: 0.08))
                                if discounted {
                                    Text("\(item.price)")
                                        .font(.system(size: 10, design: .monospaced))
                                        .strikethrough()
                                        .foregroundStyle(.secondary)
                                    Text("半价")
                                        .font(.system(size: 8.8, weight: .bold))
                                        .foregroundStyle(.orange)
                                }
                            }
                            Spacer()
                            Button {
                                buyItem(item)
                            } label: {
                                Text(canAfford ? "帮她点单" : "余额不足")
                                    .font(.system(size: 10.6, weight: .semibold, design: .rounded))
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 4.5)
                                    .background(
                                        canAfford ? item.accent : Color.primary.opacity(0.07),
                                        in: Capsule()
                                    )
                                    .foregroundStyle(canAfford ? .white : .secondary)
                            }
                            .buttonStyle(.plain)
                            .disabled(!canAfford)
                        }
                    }
                    .padding(10)
                    .frame(maxWidth: .infinity, minHeight: 132, alignment: .topLeading)
                    .background(
                        isCraved ? item.accent.opacity(0.08) : Color.primary.opacity(0.03),
                        in: RoundedRectangle(cornerRadius: 12, style: .continuous)
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .stroke(isCraved ? Color.pink.opacity(0.55) : Color.primary.opacity(0.08), lineWidth: isCraved ? 1.4 : 1)
                    )
                }
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.025), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - 4. Autonomous & Host-Assisted Purchase Ledger

    private func purchaseLedgerCard(snap: ModulatorSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("🧾 大肥鱼的消费账本（她自己买了什么一目了然）")
                    .font(.system(size: 13.5, weight: .bold, design: .rounded))
                Spacer()
                Text("共 \(snap.recent_purchases.count) 条记录")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.secondary)
            }

            if snap.recent_purchases.isEmpty {
                Text("还没有买过东西呢~ 等她饿了或馋了，就会拿着你的贝壳币自己跑去小卖部下单哦！")
                    .font(.system(size: 11.5, design: .rounded))
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 6)
            } else {
                VStack(alignment: .leading, spacing: 6) {
                    ForEach(snap.recent_purchases.prefix(12)) { rec in
                        HStack(spacing: 8) {
                            Text(rec.emoji)
                                .font(.system(size: 16))
                            VStack(alignment: .leading, spacing: 1) {
                                HStack(spacing: 6) {
                                    Text(rec.item_name)
                                        .font(.system(size: 11.8, weight: .semibold, design: .rounded))
                                    Text(rec.autonomous ? "🤖 她自己买的" : "👤 帮她点单")
                                        .font(.system(size: 9.2, weight: .bold))
                                        .foregroundStyle(rec.autonomous ? .blue : .secondary)
                                        .padding(.horizontal, 5.5)
                                        .padding(.vertical, 1.5)
                                        .background(
                                            (rec.autonomous ? Color.blue.opacity(0.11) : Color.primary.opacity(0.06)),
                                            in: Capsule()
                                        )
                                }
                                Text(rec.reason)
                                    .font(.system(size: 10.2, design: .rounded))
                                    .foregroundStyle(.secondary)
                                    .lineLimit(2)
                            }
                            Spacer()
                            VStack(alignment: .trailing, spacing: 1) {
                                Text("-\(rec.price_paid) 🐚")
                                    .font(.system(size: 11.5, weight: .bold, design: .monospaced))
                                    .foregroundStyle(.orange)
                                Text(Self.receiptTimeFormatter.string(from: Date(timeIntervalSince1970: TimeInterval(rec.ts_unix))))
                                    .font(.system(size: 9.5, design: .monospaced))
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(Color.primary.opacity(0.03), in: RoundedRectangle(cornerRadius: 9))
                    }
                }
            }
        }
        .padding(14)
        .background(Color.primary.opacity(0.025), in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(Color.primary.opacity(0.08), lineWidth: 1)
        )
    }

    // MARK: - Helpers

    private func buyItem(_ item: ShopCatalogItem) {
        let expr: String
        switch item.id {
        case "white_rice", "ramen_egg": expr = "food_rice_bowl"
        case "salmon_bowl": expr = "food_rice_chomp"
        case "americano_coffee", "coffee_corner": expr = "food_coffee"
        case "hot_cocoa", "warm_milk": expr = "food_cocoa"
        case "heat_patch": expr = "stress_heatpatch"
        case "dark_chocolate", "strawberry_cake": expr = "food_cookie"
        default: expr = "aff_blush_shy"
        }
        spriteBank.triggerTemporaryExpression(expr, durationSecs: 6.0)
        client.buyShopItem(item.id)
    }

    private func filterPill(_ label: String, idx: Int) -> some View {
        let active = local.selectedFilter == idx
        return Button {
            local.selectedFilter = idx
        } label: {
            Text(label)
                .font(.system(size: 10.6, weight: .semibold, design: .rounded))
                .padding(.horizontal, 9)
                .padding(.vertical, 4)
                .background(active ? Color.blue : Color.primary.opacity(0.06), in: Capsule())
                .foregroundStyle(active ? .white : .secondary)
        }
        .buttonStyle(.plain)
    }

    private func statChip(_ title: String, _ value: String, color: Color) -> some View {
        HStack(spacing: 4) {
            Circle().fill(color).frame(width: 6.5, height: 6.5)
            Text(title)
                .font(.system(size: 10, weight: .medium))
                .foregroundStyle(.secondary)
            Text(value)
                .font(.system(size: 10.4, weight: .bold, design: .monospaced))
                .foregroundStyle(color)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 3.5)
        .background(color.opacity(0.09), in: Capsule())
    }

    private func hungerLabel(_ h: Double) -> String {
        if h >= 0.55 { return String(format: "+%.0f%% 很饿", h * 100) }
        if h >= 0.30 { return String(format: "+%.0f%% 微饿", h * 100) }
        if h <= -0.25 { return String(format: "%.0f%% 饱腹", h * 100) }
        return "平稳"
    }
}
