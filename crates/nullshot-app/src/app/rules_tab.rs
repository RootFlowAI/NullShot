use super::*;
use core_redact::{
    CustomRedactRule, EvalSpanStatus, RedactionRuleSet, RuleMatchMode, WhitelistEntry,
    evaluate_text_with_rules, validate_rule_pattern,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RulesSubTab {
    Custom,
    Whitelist,
    Builtin,
}

pub(super) struct RulesPageState {
    pub sub_tab: RulesSubTab,
    pub new_pattern: String,
    pub new_mode: RuleMatchMode,
    pub new_case_sensitive: bool,
    pub input_error: Option<String>,
    pub search_query: String,
    pub new_whitelist: String,
    pub test_text: String,
}

impl Default for RulesPageState {
    fn default() -> Self {
        Self {
            sub_tab: RulesSubTab::Custom,
            new_pattern: String::new(),
            new_mode: RuleMatchMode::Keyword,
            new_case_sensitive: false,
            input_error: None,
            search_query: String::new(),
            new_whitelist: String::new(),
            test_text: "联系 alice@company.com，访问 api.internal.corp，本地 127.0.0.1，Key: sk-proj-9K4mX7vQ2nR8".into(),
        }
    }
}

impl NullShotApp {
    fn add_custom_rules_from_input(&mut self) -> bool {
        let raw = self.rules_ui.new_pattern.trim().to_string();
        if raw.is_empty() {
            return false;
        }
        let mode = self.rules_ui.new_mode;
        let case_sensitive = self.rules_ui.new_case_sensitive;

        // In Regex mode, preserve commas inside quantifiers like `\d{4,8}` (only split on newlines).
        // In Keyword / Wildcard mode, allow batch paste split by newline, comma, or semicolon.
        let candidates: Vec<String> = if mode == RuleMatchMode::Regex {
            raw.lines()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        } else {
            raw.split(|c| matches!(c, '\n' | '\r' | ',' | '，' | ';' | '；'))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };

        for pat in &candidates {
            if let Err(err) = validate_rule_pattern(pat, mode) {
                self.rules_ui.input_error = Some(err);
                return false;
            }
        }

        let mut added = 0usize;
        for pat in candidates {
            let dup = self.default_redact.rules.custom_rules.iter().any(|r| {
                r.mode == mode
                    && r.case_sensitive == case_sensitive
                    && r.pattern.eq_ignore_ascii_case(&pat)
            });
            if !dup {
                self.default_redact.rules.custom_rules.insert(
                    0,
                    CustomRedactRule {
                        pattern: pat,
                        mode,
                        case_sensitive,
                        enabled: true,
                    },
                );
                added += 1;
            }
        }

        self.rules_ui.new_pattern.clear();
        self.rules_ui.input_error = None;
        if added > 0 {
            self.last_message = match self.lang {
                Lang::Zh => format!("已添加 {added} 条自定义脱敏规则"),
                Lang::En => format!("Added {added} custom redaction rule(s)"),
            };
            true
        } else {
            self.last_message = tr(self.lang, "该规则已存在", "Rule already exists").into();
            false
        }
    }

    fn add_whitelist_from_input(&mut self) -> bool {
        let raw = self.rules_ui.new_whitelist.trim().to_string();
        if raw.is_empty() {
            return false;
        }
        let items: Vec<String> = raw
            .split(|c| matches!(c, '\n' | '\r' | ',' | '，' | ';' | '；'))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let mut added = 0usize;
        for item in items {
            let dup = self
                .default_redact
                .rules
                .whitelist
                .iter()
                .any(|w| w.pattern.eq_ignore_ascii_case(&item));
            if !dup {
                self.default_redact
                    .rules
                    .whitelist
                    .insert(0, WhitelistEntry::new(item));
                added += 1;
            }
        }
        self.rules_ui.new_whitelist.clear();
        if added > 0 {
            self.last_message = match self.lang {
                Lang::Zh => format!("已添加 {added} 条白名单排除项"),
                Lang::En => format!("Added {added} whitelist item(s)"),
            };
            true
        } else {
            self.last_message = tr(self.lang, "该白名单条目已存在", "Whitelist entry already exists").into();
            false
        }
    }

    fn import_rules_from_file(&mut self) -> bool {
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr(self.lang, "导入脱敏词库 (JSON / TXT)", "Import Redaction Rules (JSON / TXT)"))
            .add_filter(tr(self.lang, "词库文件", "Rule Files"), &["json", "txt"])
            .pick_file()
        else {
            return false;
        };
        let Ok(content) = std::fs::read_to_string(&path) else {
            self.last_message = tr(self.lang, "读取词库文件失败", "Failed to read rule file").into();
            return false;
        };

        // Try structured JSON RedactionRuleSet first
        if let Ok(imported) = serde_json::from_str::<RedactionRuleSet>(&content) {
            let mut added_r = 0usize;
            for rule in imported.custom_rules {
                let pat = rule.pattern.trim();
                if pat.is_empty() || validate_rule_pattern(pat, rule.mode).is_err() {
                    continue;
                }
                let dup = self.default_redact.rules.custom_rules.iter().any(|r| {
                    r.mode == rule.mode && r.pattern.eq_ignore_ascii_case(pat)
                });
                if !dup {
                    self.default_redact.rules.custom_rules.push(rule);
                    added_r += 1;
                }
            }
            let mut added_w = 0usize;
            for wl in imported.whitelist {
                let pat = wl.pattern.trim();
                if pat.is_empty() {
                    continue;
                }
                let dup = self
                    .default_redact
                    .rules
                    .whitelist
                    .iter()
                    .any(|w| w.pattern.eq_ignore_ascii_case(pat));
                if !dup {
                    self.default_redact.rules.whitelist.push(wl);
                    added_w += 1;
                }
            }
            self.last_message = match self.lang {
                Lang::Zh => format!("导入完成：新增 {added_r} 条规则、{added_w} 条白名单"),
                Lang::En => format!("Imported {added_r} rule(s) & {added_w} whitelist entry(ies)"),
            };
            return added_r > 0 || added_w > 0;
        }

        // Plain-text fallback: one keyword per line (ignoring # comments)
        let mut added = 0usize;
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let dup = self
                .default_redact
                .rules
                .custom_rules
                .iter()
                .any(|r| r.mode == RuleMatchMode::Keyword && r.pattern.eq_ignore_ascii_case(trimmed));
            if !dup {
                self.default_redact
                    .rules
                    .custom_rules
                    .push(CustomRedactRule::keyword(trimmed));
                added += 1;
            }
        }
        self.last_message = match self.lang {
            Lang::Zh => format!("已从文本导入 {added} 条关键词规则"),
            Lang::En => format!("Imported {added} keyword rule(s) from text"),
        };
        added > 0
    }

    fn export_rules_to_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title(tr(self.lang, "导出脱敏词库", "Export Redaction Rules"))
            .set_file_name("nullshot-redaction-rules.json")
            .add_filter("JSON", &["json"])
            .save_file()
        else {
            return;
        };
        match serde_json::to_string_pretty(&self.default_redact.rules) {
            Ok(json) => {
                if std::fs::write(&path, json).is_ok() {
                    self.last_message = match self.lang {
                        Lang::Zh => format!("已导出词库到 {}", display_short_path(&path)),
                        Lang::En => format!("Exported rules to {}", display_short_path(&path)),
                    };
                } else {
                    self.last_message = tr(self.lang, "导出写入失败", "Failed to write export file").into();
                }
            }
            Err(_) => {
                self.last_message = tr(self.lang, "序列化词库失败", "Failed to serialize rules").into();
            }
        }
    }

    pub(super) fn render_rules_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let l = self.lang;
        let mut changed = false;

        // ── Top Header Bar (Title + Live Summary + Import / Export) ──
        let header_w = ui.available_width().max(260.0);
        ui.allocate_ui_with_layout(
            Vec2::new(header_w, 28.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if mac_button(ui, tr(l, "导出", "Export"), MacBtnStyle::Secondary, p).clicked() {
                    self.export_rules_to_file();
                }
                if mac_button(ui, tr(l, "导入", "Import"), MacBtnStyle::Secondary, p).clicked()
                    && self.import_rules_from_file()
                {
                    changed = true;
                }
                let left_w = ui.available_width().max(120.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(
                            egui::RichText::new(tr(l, "脱敏词库", "Redaction Rules"))
                                .size(17.0)
                                .strong()
                                .color(p.text_primary),
                        );
                    },
                );
            },
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr(
                l,
                "配置一键智能打码的自定义敏感规则、白名单排除项与内置检测类型，支持关键词、通配符与正则。",
                "Manage custom redaction rules, whitelist exclusions, and built-in detectors for one-click Auto-Redact.",
            ))
            .size(11.5)
            .color(p.text_secondary),
        );
        ui.add_space(10.0);

        // ── Top 3-Tab Segmented Switch ──
        let custom_total = self.default_redact.rules.custom_rules.len();
        let wl_total = self.default_redact.rules.whitelist.len();
        let builtin_on = self.default_redact.rules.builtins.enabled_count()
            + usize::from(self.default_redact.auto_redact_chat_identity);

        let tab_custom_lbl = match l {
            Lang::Zh => format!("自定义词库 ({custom_total})"),
            Lang::En => format!("Custom Rules ({custom_total})"),
        };
        let tab_wl_lbl = match l {
            Lang::Zh => format!("白名单 ({wl_total})"),
            Lang::En => format!("Whitelist ({wl_total})"),
        };
        let tab_builtin_lbl = match l {
            Lang::Zh => format!("内置规则 ({builtin_on}/9)"),
            Lang::En => format!("Built-in ({builtin_on}/9)"),
        };
        segmented_control(
            ui,
            &mut self.rules_ui.sub_tab,
            &[
                (tab_custom_lbl.as_str(), RulesSubTab::Custom),
                (tab_wl_lbl.as_str(), RulesSubTab::Whitelist),
                (tab_builtin_lbl.as_str(), RulesSubTab::Builtin),
            ],
            p,
            true,
        );
        ui.add_space(10.0);

        // Reserve bottom space for the Live Rule Test Sandbox so it stays immediately accessible
        let sandbox_reserve = 148.0;
        let scroll_h = (ui.available_height() - sandbox_reserve).max(160.0);

        egui::ScrollArea::vertical()
            .id_salt("rules_page_body_scroll")
            .auto_shrink([false, false])
            .max_height(scroll_h)
            .show(ui, |ui| match self.rules_ui.sub_tab {
                RulesSubTab::Custom => {
                    // 1. Add Rule Composer Card
                    inset_group(ui, p, |ui| {
                        ui.add_space(9.0);
                        let row_w = ui.available_width().max(240.0);
                        let mut trigger_add = false;
                        ui.allocate_ui_with_layout(
                            Vec2::new(row_w, 28.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let can_add = !self.rules_ui.new_pattern.trim().is_empty();
                                if mac_button_enabled(
                                    ui,
                                    can_add,
                                    tr(l, "添加规则", "Add Rule"),
                                    MacBtnStyle::Primary,
                                    p,
                                )
                                .clicked()
                                {
                                    trigger_add = true;
                                }
                                let inp_w = ui.available_width().max(120.0);
                                let hint = match self.rules_ui.new_mode {
                                    RuleMatchMode::Keyword => tr(
                                        l,
                                        "输入敏感词（如公司名、代号），支持逗号/换行批量粘贴，回车添加",
                                        "Enter keyword(s), comma or newline separated, press Enter",
                                    ),
                                    RuleMatchMode::Wildcard => tr(
                                        l,
                                        "输入通配符（如 *.internal.corp、rootflow-*），回车添加",
                                        "Enter wildcard pattern (e.g. *.internal.corp), press Enter",
                                    ),
                                    RuleMatchMode::Regex => tr(
                                        l,
                                        r"输入正则表达式（如 ORD-\d{6}、tenant_[a-z0-9]+），回车添加",
                                        r"Enter regex pattern (e.g. ORD-\d{6}), press Enter",
                                    ),
                                };
                                let resp = ui.add_sized(
                                    Vec2::new(inp_w, 26.0),
                                    egui::TextEdit::singleline(&mut self.rules_ui.new_pattern)
                                        .hint_text(hint),
                                );
                                if resp.changed() {
                                    self.rules_ui.input_error = None;
                                }
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    trigger_add = true;
                                }
                            },
                        );

                        ui.add_space(7.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(row_w, 26.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                mac_toggle(ui, &mut self.rules_ui.new_case_sensitive, p);
                                ui.label(
                                    egui::RichText::new(tr(l, "区分大小写", "Case Sensitive"))
                                        .size(11.5)
                                        .color(p.text_secondary),
                                );
                                let left_w = ui.available_width().max(160.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 26.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        ui.label(
                                            egui::RichText::new(tr(l, "匹配模式", "Mode"))
                                                .size(11.5)
                                                .color(p.text_secondary),
                                        );
                                        ui.allocate_ui(Vec2::new(204.0, 24.0), |ui| {
                                            if segmented_control(
                                                ui,
                                                &mut self.rules_ui.new_mode,
                                                &[
                                                    (tr(l, "关键词", "Keyword"), RuleMatchMode::Keyword),
                                                    (tr(l, "通配符", "Wildcard"), RuleMatchMode::Wildcard),
                                                    (tr(l, "正则", "Regex"), RuleMatchMode::Regex),
                                                ],
                                                p,
                                                true,
                                            ) {
                                                self.rules_ui.input_error = None;
                                            }
                                        });
                                    },
                                );
                            },
                        );

                        if let Some(err) = &self.rules_ui.input_error {
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(err)
                                    .size(11.0)
                                    .color(Color32::from_rgb(235, 64, 52)),
                            );
                        }
                        if trigger_add && self.add_custom_rules_from_input() {
                            changed = true;
                        }
                        ui.add_space(8.0);
                    });

                    ui.add_space(9.0);

                    // 2. Clean Structured Table/List of Custom Rules (NO TAG CHIPS!)
                    inset_group(ui, p, |ui| {
                        let total = self.default_redact.rules.custom_rules.len();
                        let enabled_cnt = self.default_redact.rules.enabled_custom_count();

                        // List Header Strip (Search + Summary + Bulk Actions)
                        ui.add_space(7.0);
                        let hdr_w = ui.available_width().max(240.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(hdr_w, 26.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if total > 0 {
                                    if mac_button(ui, tr(l, "清空", "Clear"), MacBtnStyle::Ghost, p)
                                        .clicked()
                                    {
                                        self.default_redact.rules.custom_rules.clear();
                                        changed = true;
                                    }
                                    let all_on = enabled_cnt == total;
                                    let toggle_all_lbl = if all_on {
                                        tr(l, "全部停用", "Disable All")
                                    } else {
                                        tr(l, "全部启用", "Enable All")
                                    };
                                    if mac_button(ui, toggle_all_lbl, MacBtnStyle::Ghost, p).clicked() {
                                        let target = !all_on;
                                        for r in &mut self.default_redact.rules.custom_rules {
                                            r.enabled = target;
                                        }
                                        changed = true;
                                    }
                                }
                                let left_w = ui.available_width().max(120.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 26.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if total > 0 {
                                            ui.add_sized(
                                                Vec2::new(160.0, 22.0),
                                                egui::TextEdit::singleline(&mut self.rules_ui.search_query)
                                                    .hint_text(tr(l, "筛选规则…", "Filter rules…")),
                                            );
                                        }
                                        let sum = match l {
                                            Lang::Zh => format!("共 {total} 条 · 已启用 {enabled_cnt} 条"),
                                            Lang::En => format!("{total} total · {enabled_cnt} active"),
                                        };
                                        ui.label(
                                            egui::RichText::new(sum)
                                                .size(11.0)
                                                .color(p.text_muted),
                                        );
                                    },
                                );
                            },
                        );
                        ui.add_space(6.0);
                        inset_divider(ui, p);

                        if self.default_redact.rules.custom_rules.is_empty() {
                            ui.add_space(20.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(tr(
                                        l,
                                        "还没有自定义脱敏规则",
                                        "No custom redaction rules yet",
                                    ))
                                    .size(12.5)
                                    .color(p.text_secondary),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(tr(
                                        l,
                                        "可在上方添加公司名、客户花名、内部域名（*.corp）或订单号正则",
                                        "Add company names, codenames, wildcards (*.corp), or regexes above",
                                    ))
                                    .size(11.0)
                                    .color(p.text_muted),
                                );
                                ui.add_space(8.0);
                                if mac_button(
                                    ui,
                                    tr(l, "填入 3 条示例规则体验", "Insert 3 Sample Rules"),
                                    MacBtnStyle::Secondary,
                                    p,
                                )
                                .clicked()
                                {
                                    self.default_redact.rules.custom_rules.extend([
                                        CustomRedactRule {
                                            pattern: "*.internal.corp".into(),
                                            mode: RuleMatchMode::Wildcard,
                                            case_sensitive: false,
                                            enabled: true,
                                        },
                                        CustomRedactRule {
                                            pattern: r"ORD-\d{6}".into(),
                                            mode: RuleMatchMode::Regex,
                                            case_sensitive: true,
                                            enabled: true,
                                        },
                                        CustomRedactRule::keyword(tr(l, "内部机密", "Confidential")),
                                    ]);
                                    changed = true;
                                }
                            });
                            ui.add_space(20.0);
                        } else {
                            let q = self.rules_ui.search_query.trim().to_lowercase();
                            let mut remove_idx: Option<usize> = None;
                            let mut shown = 0usize;
                            for (idx, rule) in self.default_redact.rules.custom_rules.iter_mut().enumerate() {
                                if !q.is_empty() && !rule.pattern.to_lowercase().contains(&q) {
                                    continue;
                                }
                                if shown > 0 {
                                    inset_divider(ui, p);
                                }
                                shown += 1;
                                let row_w = ui.available_width().max(240.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(row_w, 36.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if mac_icon_btn(
                                            ui,
                                            IconKind::Trash,
                                            tr(l, "删除该规则", "Delete rule"),
                                            true,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }

                                        let mode_txt = match rule.mode {
                                            RuleMatchMode::Keyword => tr(l, "关键词", "Keyword"),
                                            RuleMatchMode::Wildcard => tr(l, "通配符", "Wildcard"),
                                            RuleMatchMode::Regex => tr(l, "正则", "Regex"),
                                        };
                                        let meta = if rule.case_sensitive {
                                            format!("{mode_txt} · Aa")
                                        } else {
                                            mode_txt.to_string()
                                        };
                                        ui.label(
                                            egui::RichText::new(meta)
                                                .size(11.0)
                                                .color(p.text_muted),
                                        );

                                        let left_w = ui.available_width().max(120.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(left_w, 36.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 10.0;
                                                if mac_toggle(ui, &mut rule.enabled, p).changed() {
                                                    changed = true;
                                                }
                                                let mut rt = egui::RichText::new(&rule.pattern)
                                                    .size(12.5)
                                                    .color(if rule.enabled {
                                                        p.text_primary
                                                    } else {
                                                        p.text_muted
                                                    });
                                                if rule.mode != RuleMatchMode::Keyword {
                                                    rt = rt.monospace();
                                                }
                                                ui.add(egui::Label::new(rt).truncate());
                                            },
                                        );
                                    },
                                );
                            }
                            if shown == 0 {
                                ui.add_space(14.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        egui::RichText::new(tr(l, "没有匹配的规则", "No matching rules"))
                                            .size(12.0)
                                            .color(p.text_muted),
                                    );
                                });
                                ui.add_space(14.0);
                            }
                            if let Some(i) = remove_idx {
                                self.default_redact.rules.custom_rules.remove(i);
                                changed = true;
                            }
                        }
                    });
                }

                RulesSubTab::Whitelist => {
                    // 1. Add Whitelist Composer Card
                    inset_group(ui, p, |ui| {
                        ui.add_space(9.0);
                        ui.label(
                            egui::RichText::new(tr(
                                l,
                                "命中白名单的内容在「一键打码」时自动放行，防止误遮官网、本地 IP 或公开示例。",
                                "Matches containing any active whitelist entry are always preserved during Auto-Redact.",
                            ))
                            .size(11.5)
                            .color(p.text_secondary),
                        );
                        ui.add_space(7.0);
                        let row_w = ui.available_width().max(240.0);
                        let mut trigger_add = false;
                        ui.allocate_ui_with_layout(
                            Vec2::new(row_w, 28.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let can_add = !self.rules_ui.new_whitelist.trim().is_empty();
                                if mac_button_enabled(
                                    ui,
                                    can_add,
                                    tr(l, "添加白名单", "Add Entry"),
                                    MacBtnStyle::Primary,
                                    p,
                                )
                                .clicked()
                                {
                                    trigger_add = true;
                                }
                                let inp_w = ui.available_width().max(120.0);
                                let resp = ui.add_sized(
                                    Vec2::new(inp_w, 26.0),
                                    egui::TextEdit::singleline(&mut self.rules_ui.new_whitelist)
                                        .hint_text(tr(
                                            l,
                                            "如：rootflowai.com, 127.0.0.1（支持逗号/换行批量粘贴，回车添加）",
                                            "e.g. example.com, 127.0.0.1 (comma/newline separated)",
                                        )),
                                );
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    trigger_add = true;
                                }
                            },
                        );
                        if trigger_add && self.add_whitelist_from_input() {
                            changed = true;
                        }
                        ui.add_space(8.0);
                    });

                    ui.add_space(9.0);

                    // 2. Clean Structured Whitelist Table (NO TAG CHIPS!)
                    inset_group(ui, p, |ui| {
                        let total = self.default_redact.rules.whitelist.len();
                        let enabled_cnt = self.default_redact.rules.enabled_whitelist_count();

                        ui.add_space(7.0);
                        let hdr_w = ui.available_width().max(240.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(hdr_w, 24.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if total > 0
                                    && mac_button(ui, tr(l, "清空", "Clear"), MacBtnStyle::Ghost, p)
                                        .clicked()
                                {
                                    self.default_redact.rules.whitelist.clear();
                                    changed = true;
                                }
                                let left_w = ui.available_width().max(120.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        let sum = match l {
                                            Lang::Zh => format!("共 {total} 条白名单 · 已启用 {enabled_cnt} 条"),
                                            Lang::En => format!("{total} whitelist entries · {enabled_cnt} active"),
                                        };
                                        ui.label(
                                            egui::RichText::new(sum).size(11.0).color(p.text_muted),
                                        );
                                    },
                                );
                            },
                        );
                        ui.add_space(6.0);
                        inset_divider(ui, p);

                        if self.default_redact.rules.whitelist.is_empty() {
                            ui.add_space(20.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    egui::RichText::new(tr(
                                        l,
                                        "当前没有白名单条目",
                                        "No whitelist entries yet",
                                    ))
                                    .size(12.5)
                                    .color(p.text_secondary),
                                );
                                ui.add_space(8.0);
                                if mac_button(
                                    ui,
                                    tr(l, "加入常用白名单 (127.0.0.1 / localhost)", "Add Common (127.0.0.1 / localhost)"),
                                    MacBtnStyle::Secondary,
                                    p,
                                )
                                .clicked()
                                {
                                    self.default_redact.rules.whitelist.extend([
                                        WhitelistEntry::new("127.0.0.1"),
                                        WhitelistEntry::new("localhost"),
                                    ]);
                                    changed = true;
                                }
                            });
                            ui.add_space(20.0);
                        } else {
                            let mut remove_idx: Option<usize> = None;
                            for (idx, item) in self.default_redact.rules.whitelist.iter_mut().enumerate() {
                                if idx > 0 {
                                    inset_divider(ui, p);
                                }
                                let row_w = ui.available_width().max(240.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(row_w, 36.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        if mac_icon_btn(
                                            ui,
                                            IconKind::Trash,
                                            tr(l, "删除白名单条目", "Delete entry"),
                                            true,
                                            p,
                                        )
                                        .clicked()
                                        {
                                            remove_idx = Some(idx);
                                        }
                                        ui.label(
                                            egui::RichText::new(tr(l, "始终放行", "Always allow"))
                                                .size(11.0)
                                                .color(p.green),
                                        );
                                        let left_w = ui.available_width().max(120.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(left_w, 36.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 10.0;
                                                if mac_toggle(ui, &mut item.enabled, p).changed() {
                                                    changed = true;
                                                }
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&item.pattern)
                                                            .monospace()
                                                            .size(12.5)
                                                            .color(if item.enabled {
                                                                p.text_primary
                                                            } else {
                                                                p.text_muted
                                                            }),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                    },
                                );
                            }
                            if let Some(i) = remove_idx {
                                self.default_redact.rules.whitelist.remove(i);
                                changed = true;
                            }
                        }
                    });
                }

                RulesSubTab::Builtin => {
                    inset_group(ui, p, |ui| {
                        ui.add_space(7.0);
                        let hdr_w = ui.available_width().max(240.0);
                        ui.allocate_ui_with_layout(
                            Vec2::new(hdr_w, 24.0),
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if mac_button(
                                    ui,
                                    tr(l, "全部开启", "Enable All"),
                                    MacBtnStyle::Ghost,
                                    p,
                                )
                                .clicked()
                                {
                                    self.default_redact.rules.builtins = Default::default();
                                    self.default_redact.auto_redact_chat_identity = true;
                                    changed = true;
                                }
                                let left_w = ui.available_width().max(120.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(left_w, 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(tr(
                                                l,
                                                "按需开关内置检测类型（例如写技术文档时可暂时关闭 IPv4）",
                                                "Toggle individual built-in sensitive detectors on or off",
                                            ))
                                            .size(11.0)
                                            .color(p.text_muted),
                                        );
                                    },
                                );
                            },
                        );
                        ui.add_space(6.0);
                        inset_divider(ui, p);

                        let b = &mut self.default_redact.rules.builtins;
                        let rows: [(&str, &str, &mut bool); 9] = [
                            (
                                tr(l, "API 密钥与令牌", "API Keys & Tokens"),
                                "sk-… / AKIA… / ghp_… / AIza… / xoxb-… / pk_live_…",
                                &mut b.api_key,
                            ),
                            (
                                tr(l, "JWT 令牌", "JWT Tokens"),
                                "eyJhbGciOi… . eyJzdWIiOi…",
                                &mut b.jwt,
                            ),
                            (
                                tr(l, "电子邮箱", "Email Addresses"),
                                "alice@company.com",
                                &mut b.email,
                            ),
                            (
                                tr(l, "手机号与电话", "Phone Numbers"),
                                "138-xxxx-xxxx / +86 138…",
                                &mut b.phone,
                            ),
                            (
                                tr(l, "IPv4 地址", "IPv4 Addresses"),
                                "192.168.1.10 / 10.0.0.8",
                                &mut b.ip_address,
                            ),
                            (
                                tr(l, "密码与凭据字段", "Password & Secret Fields"),
                                "password=… / secret:… / access_token=…",
                                &mut b.credential_field,
                            ),
                            (
                                tr(l, "身份证与银行卡号", "National ID & Bank Cards"),
                                tr(l, "18 位身份证号、通过 Luhn 校验的银行卡号", "18-digit ID numbers & Luhn-valid card numbers"),
                                &mut b.national_or_card_id,
                            ),
                            (
                                tr(l, "高熵随机密钥", "High-Entropy Secrets"),
                                tr(l, "24 位以上含大小写与数字的高熵随机令牌", "24+ char mixed-case high-entropy random tokens"),
                                &mut b.high_entropy_secret,
                            ),
                            (
                                tr(l, "聊天头像与昵称", "Chat Avatars & Nicknames"),
                                tr(l, "微信 / 企微 / QQ / 飞书等聊天头像、昵称与 @提及", "Avatars, nicknames & @mentions in chat apps"),
                                &mut self.default_redact.auto_redact_chat_identity,
                            ),
                        ];

                        for (idx, (title, sub, val)) in rows.into_iter().enumerate() {
                            if idx > 0 {
                                inset_divider(ui, p);
                            }
                            setting_row(ui, title, Some(sub), p, |ui| {
                                if mac_toggle(ui, val, p).changed() {
                                    changed = true;
                                }
                            });
                        }
                    });
                }
            });

        ui.add_space(10.0);

        // ── Pinned Live Rule Test Sandbox Card ──
        let spans = evaluate_text_with_rules(&self.rules_ui.test_text, &self.default_redact.rules);
        let red_cnt = spans
            .iter()
            .filter(|s| matches!(s.status, EvalSpanStatus::Redacted { .. }))
            .count();
        let wl_cnt = spans
            .iter()
            .filter(|s| matches!(s.status, EvalSpanStatus::Whitelisted { .. }))
            .count();

        inset_group(ui, p, |ui| {
            ui.add_space(8.0);
            let w = ui.available_width().max(240.0);
            ui.allocate_ui_with_layout(
                Vec2::new(w, 20.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let stat = match l {
                        Lang::Zh => format!("将打码 {red_cnt} 处 · 白名单放行 {wl_cnt} 处"),
                        Lang::En => format!("{red_cnt} redacted · {wl_cnt} whitelisted"),
                    };
                    ui.label(
                        egui::RichText::new(stat)
                            .size(11.0)
                            .color(if red_cnt > 0 {
                                Color32::from_rgb(235, 64, 52)
                            } else {
                                p.text_muted
                            }),
                    );
                    let lw = ui.available_width().max(100.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(lw, 20.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(
                                egui::RichText::new(tr(l, "实时命中测试", "Live Rule Tester"))
                                    .size(12.0)
                                    .strong()
                                    .color(p.text_primary),
                            );
                        },
                    );
                },
            );
            ui.add_space(5.0);
            ui.add_sized(
                Vec2::new(w, 26.0),
                egui::TextEdit::singleline(&mut self.rules_ui.test_text).hint_text(tr(
                    l,
                    "粘贴任意文本实时验证命中与白名单放行效果…",
                    "Paste sample text to verify matching & whitelist rules live…",
                )),
            );
            ui.add_space(6.0);

            // Highlighted preview output using egui LayoutJob
            let mut job = egui::text::LayoutJob::default();
            let text = self.rules_ui.test_text.as_str();
            let mut cursor = 0usize;
            let base_fmt = egui::TextFormat {
                font_id: FontId::proportional(11.5),
                color: p.text_primary,
                ..Default::default()
            };
            for sp in &spans {
                if sp.range.start > cursor && sp.range.start <= text.len() {
                    job.append(&text[cursor..sp.range.start], 0.0, base_fmt.clone());
                }
                if sp.range.start < sp.range.end && sp.range.end <= text.len() {
                    let fmt = match &sp.status {
                        EvalSpanStatus::Redacted { .. } => egui::TextFormat {
                            font_id: FontId::monospace(11.5),
                            color: Color32::from_rgb(220, 48, 40),
                            background: Color32::from_rgba_unmultiplied(235, 64, 52, 26),
                            ..Default::default()
                        },
                        EvalSpanStatus::Whitelisted { .. } => egui::TextFormat {
                            font_id: FontId::monospace(11.5),
                            color: p.green,
                            background: Color32::from_rgba_unmultiplied(40, 184, 88, 24),
                            ..Default::default()
                        },
                    };
                    job.append(&text[sp.range.start..sp.range.end], 0.0, fmt);
                    cursor = sp.range.end;
                }
            }
            if cursor < text.len() {
                job.append(&text[cursor..], 0.0, base_fmt);
            }
            if text.is_empty() {
                job.append(
                    tr(l, "输入文本后在此实时高亮显示命中结果", "Highlighted matches appear here"),
                    0.0,
                    egui::TextFormat {
                        font_id: FontId::proportional(11.5),
                        color: p.text_muted,
                        ..Default::default()
                    },
                );
            }

            egui::Frame::new()
                .fill(p.track_bg)
                .corner_radius(CornerRadius::same(7))
                .stroke(Stroke::new(0.7, p.border))
                .inner_margin(egui::Margin::symmetric(9, 6))
                .show(ui, |ui| {
                    ui.set_width((w - 20.0).max(120.0));
                    ui.add(egui::Label::new(job).wrap());
                    if !spans.is_empty() {
                        ui.add_space(4.0);
                        let details: Vec<String> = spans
                            .iter()
                            .take(6)
                            .map(|sp| match &sp.status {
                                EvalSpanStatus::Redacted { rule_label, .. } => {
                                    format!("{} [{}]", sp.snippet, rule_label)
                                }
                                EvalSpanStatus::Whitelisted { matched_by } => match l {
                                    Lang::Zh => format!("{} [白名单:{matched_by}]", sp.snippet),
                                    Lang::En => format!("{} [Allow:{matched_by}]", sp.snippet),
                                },
                            })
                            .collect();
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(details.join("   ·   "))
                                    .size(10.5)
                                    .color(p.text_secondary),
                            )
                            .wrap(),
                        );
                    }
                });
            ui.add_space(8.0);
        });

        if changed {
            self.persist_config();
        }
    }
}
