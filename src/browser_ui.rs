use eframe::egui;

use super::{browser_tab_label, chat_ui, ChattyCogApp};

pub(super) fn left_sidebar_browser(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.heading("Browser");
    ui.separator();
    ui.small("A permanent ChattyCog workspace for ordinary web browsing.");
    ui.add_space(8.0);
    ui.label("Safety boundary");
    ui.small("Mapping is opt-in, bounded, and navigation-only. It does not grant page interaction authority.");
    ui.small("Websites handle anything entered into them under their own policies. Pop-ups are blocked and downloads require your approval; private-entry protection covers only this host's own pipeline.");
    ui.add_space(8.0);
    ui.label("Current browser status");
    ui.small(&app.browser_host_status);
    ui.small(&app.browser_status);
}

pub(super) fn browser_tab(ui: &mut egui::Ui, ctx: &egui::Context, app: &mut ChattyCogApp) {
    let mut apply_selected_protected_inputs = false;
    let mut apply_selected_safe_actions = false;
    let mut discard_staged_draft = false;
    render_page_tabs(ui, app);
    ui.separator();
    render_browser_controls(ui, app);
    // The browser is a native child window and can cover floating egui windows.
    // Reserve normal layout space so the WebView is positioned below the finder.
    if app.browser_find_open {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                ui.strong("Find on this site");
                if ui.small_button("Close").clicked() { app.browser_find_open = false; }
            });
            ui.label("What would you like to find?");
            ui.add(egui::TextEdit::multiline(&mut app.browser_find_question).id(egui::Id::new("browser_find_question")).desired_rows(2).desired_width(400.0).char_limit(1000));
            let current_origin = app.browser_tabs.get(app.browser_selected_tab).and_then(|tab| super::browser_origin(&tab.url));
            let has_map = current_origin.as_ref().is_some_and(|origin| app.browser_saved_site_maps.iter().any(|map| &map.origin == origin && map.state == "complete" && !map.pages.is_empty()));
            if has_map {
                ui.small("Uses the most recently saved completed map for this site.");
            } else {
                ui.checkbox(&mut app.browser_find_map_first, "Map this site first if it is not mapped");
                ui.small("Mapping uses the current page and the page/depth bounds shown in the browser.");
            }
            ui.small("Your question and up to 100 mapped page titles and addresses are sent to the selected model in bounded passes. It may open a likely mapped page in this tab.");
            if ui.add_enabled(!app.is_generating && !app.browser_find_question.trim().is_empty(), egui::Button::new("Find likely page")).clicked() {
                app.browser_find_on_site();
            }
        });
    }
    if app.browser_current_tab_is_tainted() {
        ui.group(|ui| {
            ui.colored_label(
                egui::Color32::from_rgb(180, 80, 20),
                "Protected page lockout",
            );
            ui.small(
                "Private input was sent or may have reached this tab; its outcome may be unconfirmed. Capture, inspection, site mapping, and AI analysis are withheld for the rest of this tab session. Continue directly in the live page, or open a new tab for analysis.",
            );
            if app.browser_pending_protected_execution.as_ref().is_some_and(|pending| app.browser_tabs.get(app.browser_selected_tab).is_some_and(|tab| tab.id == pending.tab_id)) {
                ui.small("Waiting for the browser's result. If it cannot arrive, you can stop waiting; the delivery outcome remains unknown.");
                if ui.button("Stop waiting for result").clicked() { app.browser_resolve_unknown_protected_execution(); }
            }
            if ui.button("Open clean analysis tab").on_hover_text("Opens a separate, non-tainted browser tab. The protected tab and its live page stay intact.").clicked() {
                app.browser_new_tab();
                app.browser_status = "Opened a clean browser tab for a separate analysis session. The protected tab remains locked down.".to_string();
            }
        });
    }
    if app.browser_page_view_open {
        egui::CollapsingHeader::new("Read-only current-page view")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.small("Captured locally. This content is not automatically sent to the AI.");
                    if ui.small_button("Close").clicked() {
                        app.browser_page_view_open = false;
                    }
                    if ui.small_button("Save source to Sandbox").clicked() {
                        app.browser_save_page_source_to_sandbox();
                    }
                    if ui
                        .add_enabled(!app.browser_capture_complete, egui::Button::new("Continue capture"))
                        .on_hover_text("Capture the next bounded segment of this page from the last verified position.")
                        .clicked()
                    {
                        app.browser_continue_page_view();
                    }
                    if ui
                        .add_enabled(
                            !app.browser_page_source_path.trim().is_empty(),
                            egui::Button::new("Prepare scratchpad note"),
                        )
                        .on_hover_text("Put a reviewable distillation request into the shared ChattyCog composer. It does not send or write anything yet.")
                        .clicked()
                    {
                        app.browser_prepare_scratchpad_distillation();
                    }
                    if ui
                        .add_enabled(
                            !app.browser_page_source_path.trim().is_empty(),
                            egui::Button::new("Start durable review"),
                        )
                        .on_hover_text("Use the shared host-managed long-document reader for this saved page source.")
                        .clicked()
                    {
                        app.browser_start_saved_source_review();
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("browser_page_view")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut app.browser_page_view)
                                .desired_width(f32::INFINITY)
                                .interactive(false),
                        );
                    });
            });
    }
    if app.browser_interaction_panel_open {
        egui::CollapsingHeader::new("Interaction proposal — read-only inspection")
            .default_open(true)
            .show(ui, |ui| {
                ui.small("No action is proposed or executed in this phase. Current field contents are not exposed here.");
                if !app.browser_interaction_notice.is_empty() {
                    ui.colored_label(
                        egui::Color32::from_rgb(180, 80, 20),
                        &app.browser_interaction_notice,
                    );
                }
                if ui.small_button("Close").clicked() { app.browser_interaction_panel_open = false; }
                if app.browser_interaction_proposal.is_none() && ui.button("Create editable staged draft").clicked() {
                    app.browser_create_interaction_draft();
                }
                if ui.add_enabled(!app.is_generating, egui::Button::new("Ask ChattyCog to propose draft")).clicked() {
                    app.browser_request_llm_interaction_proposal();
                }
                egui::ScrollArea::vertical().max_height(150.0).show(ui, |ui| {
                    for element in &app.browser_actionable_elements {
                        let state = if element.consequential || matches!(element.element_type.as_str(), "password" | "file") { "direct human only" } else if element.disabled { "disabled" } else { "eligible for future proposal" };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{} · {}", element.element_type, if element.label.is_empty() { "(unlabeled)" } else { &element.label }));
                            ui.small(state);
                            ui.small(&element.target_id);
                            if !element.options.is_empty() { ui.small(format!("{} options", element.options.len())); }
                            if element.has_value { ui.small("value present (redacted)"); }
                            if let Some(checked) = element.checked { ui.small(if checked { "currently checked" } else { "currently clear" }); }
                        });
                    }
                });
                let (proposal, buffers, remember_choices, protected) = (
                    &mut app.browser_interaction_proposal,
                    &mut app.browser_protected_input_buffers,
                    &mut app.browser_protected_input_remember,
                    &mut app.browser_protected_inputs,
                );
                let sheet_max_height = (ui.available_height() * 0.48).clamp(260.0, 440.0);
                egui::ScrollArea::vertical()
                    .id_salt("browser_completion_sheet")
                    .max_height(sheet_max_height)
                    .show(ui, |ui| {
                        if let Some(proposal) = proposal.as_mut() {
                            ui.separator();
                            ui.small("Editable host-owned draft. Private entries are temporary and never sent to the LLM.");
                            ui.small("Session remembering stays only in this running app; it is not browser autofill or a saved profile. Sites may handle submitted data under their own policies.");
                            let private_count = proposal.actions.iter().filter(|action| matches!(action.value, chattycog_gui::browser_interaction::ProposalValue::ProtectedHumanInputRequired)).count();
                            let required_count = proposal.actions.iter().filter(|action| action.required).count();
                            let required_private_missing = proposal.actions.iter().filter(|action| action.required && matches!(action.value, chattycog_gui::browser_interaction::ProposalValue::ProtectedHumanInputRequired) && !protected.has_value(&action.action_id)).count();
                            let direct_count = proposal.actions.iter().filter(|action| action.requires_direct_human_operation).count();
                            let low_risk_count = proposal.actions.iter().filter(|action| action.eligible_for_batch && !action.requires_direct_human_operation).count();
                            ui.horizontal_wrapped(|ui| {
                        ui.strong("Completion sheet");
                        ui.small(format!("{private_count} private field(s)"));
                        ui.small(format!("{required_count} required field(s)"));
                        if required_private_missing > 0 { ui.colored_label(egui::Color32::from_rgb(180, 80, 20), format!("{required_private_missing} required private field(s) still need input")); }
                        ui.small(format!("{low_risk_count} low-risk choice(s)"));
                        if direct_count > 0 { ui.small(format!("{direct_count} direct-human control(s)")); }
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut app.browser_show_required_only, "Required only");
                        if ui.small_button("Select all reviewable").clicked() {
                            for action in &mut proposal.actions {
                                action.selected = action.eligible_for_batch && !action.requires_direct_human_operation;
                            }
                        }
                        if ui.small_button("Clear selections").clicked() {
                            for action in &mut proposal.actions { action.selected = false; }
                        }
                    });
                    let mut displayed_section = None::<String>;
                    let mut select_section = None::<String>;
                    for action in &mut proposal.actions {
                        if app.browser_show_required_only && !action.required { continue; }
                        let section = if action.section.trim().is_empty() { "Other fields" } else { action.section.trim() };
                        if displayed_section.as_deref() != Some(section) {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.strong(section);
                                if ui.small_button("Select section").clicked() { select_section = Some(section.to_string()); }
                            });
                            displayed_section = Some(section.to_string());
                        }
                        ui.group(|ui| {
                            ui.horizontal_wrapped(|ui| {
                            ui.add_enabled(action.eligible_for_batch, egui::Checkbox::new(&mut action.selected, ""));
                            ui.label(&action.description);
                            if action.required { ui.colored_label(egui::Color32::from_rgb(180, 80, 20), "required"); }
                            if !action.section.trim().is_empty() { ui.small(format!("Section: {}", action.section)); }
                            if action.requires_direct_human_operation { ui.small("direct human only — use the website itself"); }
                            else if matches!(action.value, chattycog_gui::browser_interaction::ProposalValue::ProtectedHumanInputRequired) { ui.small("private human input"); }
                            else if !action.eligible_for_batch { ui.small("excluded"); }
                            else { ui.small("reviewable low-risk choice"); }
                            if matches!(action.value, chattycog_gui::browser_interaction::ProposalValue::ProtectedHumanInputRequired) {
                                let buffer = buffers.entry(action.action_id.clone()).or_default();
                                let remember_for_session = remember_choices.entry(action.action_id.clone()).or_default();
                                let changed = ui.add_enabled(action.eligible_for_batch, egui::TextEdit::singleline(buffer).password(true).hint_text("private value")).changed();
                                let remember_changed = ui.add_enabled(action.eligible_for_batch, egui::Checkbox::new(remember_for_session, "remember for this app session only")).changed();
                                if changed || remember_changed {
                                    if *remember_for_session {
                                        protected.set_remember_for_session(&action.action_id, buffer.clone());
                                    } else {
                                        protected.clear_session_remembered(&action.action_id);
                                        protected.set_use_once(&action.action_id, buffer.clone());
                                    }
                                }
                                if protected.has_value(&action.action_id) {
                                    ui.small("temporary value supplied");
                                } else if action.required {
                                    ui.colored_label(egui::Color32::from_rgb(180, 80, 20), "private input still needed");
                                }
                            } else {
                                if matches!(action.kind, chattycog_gui::browser_interaction::BrowserActionKind::SetChecked) {
                                    if let Some(current) = action.current_checked { ui.small(if current { "currently checked" } else { "currently clear" }); }
                                    let mut desired_checked = action.desired_checked.unwrap_or(true);
                                    ui.selectable_value(&mut desired_checked, true, "check/select");
                                    ui.selectable_value(&mut desired_checked, false, "uncheck/clear");
                                    action.desired_checked = Some(desired_checked);
                                }
                                let mut amended_value = None;
                                if matches!(action.kind, chattycog_gui::browser_interaction::BrowserActionKind::SelectOption) && !action.available_options.is_empty() {
                                    let mut selected = match &action.value {
                                        chattycog_gui::browser_interaction::ProposalValue::LlmProposed(value)
                                        | chattycog_gui::browser_interaction::ProposalValue::HumanAmended(value) => value.clone(),
                                        _ => String::new(),
                                    };
                                    let before = selected.clone();
                                    egui::ComboBox::from_id_salt(format!("browser-option-{}", action.action_id))
                                        .selected_text(if selected.is_empty() { "Choose an option" } else { &selected })
                                        .show_ui(ui, |ui| {
                                            for option in &action.available_options {
                                                ui.selectable_value(&mut selected, option.clone(), option);
                                            }
                                        });
                                    if selected != before && !selected.is_empty() { amended_value = Some(selected); }
                                } else {
                                    match &mut action.value {
                                        chattycog_gui::browser_interaction::ProposalValue::LlmProposed(value)
                                        | chattycog_gui::browser_interaction::ProposalValue::HumanAmended(value) => {
                                            let changed = ui.add_enabled(action.eligible_for_batch, egui::TextEdit::singleline(value).hint_text("proposed value")).changed();
                                            if changed { amended_value = Some(value.clone()); }
                                        }
                                        _ => {}
                                    }
                                }
                                if let Some(value) = amended_value {
                                    action.value = chattycog_gui::browser_interaction::ProposalValue::HumanAmended(value);
                                }
                            }
                            });
                        });
                    }
                    if let Some(section) = select_section {
                        for action in &mut proposal.actions {
                            let action_section = if action.section.trim().is_empty() { "Other fields" } else { action.section.trim() };
                            if action_section == section {
                                action.selected = action.eligible_for_batch && !action.requires_direct_human_operation;
                            }
                        }
                    }
                    let selected_safe_count = proposal.actions.iter().filter(|action| {
                        if !action.selected || !action.eligible_for_batch || action.requires_direct_human_operation { return false; }
                        match &action.kind {
                            chattycog_gui::browser_interaction::BrowserActionKind::SetChecked => true,
                            chattycog_gui::browser_interaction::BrowserActionKind::SelectOption => matches!(&action.value,
                                chattycog_gui::browser_interaction::ProposalValue::LlmProposed(value)
                                | chattycog_gui::browser_interaction::ProposalValue::HumanAmended(value)
                                if action.available_options.iter().any(|option| option == value)),
                            _ => false,
                        }
                    }).count();
                    let selected_protected_count = proposal.actions.iter().filter(|action| {
                        action.selected && action.eligible_for_batch
                            && matches!(action.kind, chattycog_gui::browser_interaction::BrowserActionKind::SetText)
                            && protected.has_value(&action.action_id)
                    }).count();
                    if ui.add_enabled(selected_protected_count + selected_safe_count > 0, egui::Button::new(format!("Apply {} selected change(s)", selected_protected_count + selected_safe_count))).on_hover_text("Applies selected private fields and low-risk choices after live validation. This does not submit the form. The tab is protected before private input is sent.").clicked() {
                        if selected_protected_count > 0 { apply_selected_protected_inputs = true; }
                        else { apply_selected_safe_actions = true; }
                    }
                    if ui.small_button("Discard staged draft").clicked() { discard_staged_draft = true; }
                }
                if !app.browser_last_safe_execution_outcomes.is_empty() {
                    ui.separator();
                    egui::CollapsingHeader::new("Last low-risk execution receipt")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.small("Contains target identifiers and outcomes only; it never records field values.");
                            if let Some(batch_id) = &app.browser_last_safe_execution_batch_id { ui.small(format!("Batch: {batch_id}")); }
                            for outcome in &app.browser_last_safe_execution_outcomes {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(&outcome.target_id);
                                    if outcome.outcome == "applied" {
                                        ui.colored_label(egui::Color32::from_rgb(40, 125, 70), "script reported applied");
                                    } else {
                                        ui.colored_label(egui::Color32::from_rgb(180, 80, 20), &outcome.outcome);
                                    }
                                });
                            }
                        });
                }
                if !app.browser_last_protected_execution_outcomes.is_empty() && app.browser_last_protected_execution_tab_id.as_deref() == app.browser_tabs.get(app.browser_selected_tab).map(|tab| tab.id.as_str()) {
                    ui.separator();
                    egui::CollapsingHeader::new("Last protected-input execution receipt")
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.small("Contains target identifiers and outcomes only. Private values are never retained or displayed. The script's report does not guarantee the website accepted or kept a value.");
                            if let Some(batch_id) = &app.browser_last_protected_execution_batch_id { ui.small(format!("Batch: {batch_id}")); }
                            for outcome in &app.browser_last_protected_execution_outcomes {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(&outcome.target_id);
                                    if outcome.outcome == "applied" {
                                        ui.colored_label(egui::Color32::from_rgb(40, 125, 70), "script reported applied");
                                    } else {
                                        ui.colored_label(egui::Color32::from_rgb(180, 80, 20), &outcome.outcome);
                                    }
                                });
                            }
                        });
                }
                    });
            });
    }
    if apply_selected_protected_inputs {
        app.browser_apply_selected_protected_inputs();
    }
    if apply_selected_safe_actions {
        app.browser_apply_selected_safe_actions();
    }
    if discard_staged_draft {
        app.browser_discard_interaction_draft();
    }
    ui.separator();

    let panel_height = ui.available_height().max(260.0);
    if app.browser_ai_panel_open {
        let max_width = (ui.available_width() - 300.0).max(260.0);
        let panel_width = app.browser_ai_panel_width.clamp(260.0, max_width);
        let panel = egui::SidePanel::right("browser_ai_mirror")
            .resizable(false)
            .exact_width(panel_width)
            .show_inside(ui, |ui| {
                // A panel's measured width otherwise expands to fit any child
                // that has a larger minimum width, undoing a rightward drag.
                // Lay out the chat in a clipped child without letting its
                // contents enlarge the panel's resize rectangle.
                let outer_rect = ui.available_rect_before_wrap();
                ui.allocate_rect(outer_rect, egui::Sense::hover());
                let mut rect = outer_rect;
                rect.min.x = (rect.min.x + 10.0).min(rect.max.x);
                let mut content = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                content.set_clip_rect(rect);
                content.horizontal(|ui| {
                    ui.heading("ChattyCog");
                    if ui.small_button("Hide").clicked() {
                        app.browser_ai_panel_open = false;
                        app.persist_browser_workspace();
                    }
                });
                content.small(
                    "This is the main ChattyCog conversation, mirrored here for browser work.",
                );
                content.separator();
                chat_ui::browser_chat_mirror(&mut content, ctx, app);
            });
        // Put the grip inside the egui panel, away from the native WebView
        // window, so the WebView cannot intercept the resize gesture.
        if let Some(width) = browser_chat_resize_grip(ui, panel.response.rect, max_width) {
            if (app.browser_ai_panel_width - width).abs() > 0.5 {
                app.browser_ai_panel_width = width;
                app.persist_browser_workspace();
            }
        }
    }

    egui::CentralPanel::default().show_inside(ui, |ui| {
        let available = ui.available_size();
        let desired = egui::vec2(available.x.max(300.0), available.y.max(panel_height));
        let (rect, _) = ui.allocate_exact_size(desired, egui::Sense::hover());
        ui.painter().rect_filled(rect, 0.0, egui::Color32::WHITE);
        ui.painter()
            .rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::LIGHT_GRAY));
        app.set_browser_host_target(rect, ui.ctx().pixels_per_point());
        let waiting_for_tab = app
            .browser_tabs
            .get(app.browser_selected_tab)
            .and_then(|tab| app.browser_hosts.get_mut(&tab.id))
            .is_some_and(|host| host.is_waiting_for_window());
        if waiting_for_tab {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Launching browser…",
                egui::TextStyle::Body.resolve(ui.style()),
                egui::Color32::DARK_GRAY,
            );
        }
    });
}

fn browser_chat_resize_grip(ui: &mut egui::Ui, panel_rect: egui::Rect, max_width: f32) -> Option<f32> {
    let grip_rect = egui::Rect::from_min_max(
        panel_rect.left_top(),
        egui::pos2((panel_rect.left() + 10.0).min(panel_rect.right()), panel_rect.bottom()),
    );
    let grip = ui.interact(grip_rect, ui.make_persistent_id("browser_chat_resize_grip"), egui::Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
        .on_hover_text("Drag to resize chat");
    let color = if grip.dragged() || grip.hovered() { ui.visuals().widgets.active.fg_stroke.color } else { ui.visuals().widgets.noninteractive.fg_stroke.color };
    ui.painter().vline(grip_rect.center().x, grip_rect.y_range(), egui::Stroke::new(1.0, color));
    grip.dragged().then(|| grip.interact_pointer_pos()).flatten()
        .map(|pointer| (panel_rect.right() - pointer.x).clamp(260.0, max_width))
}

#[cfg(test)]
mod resize_tests {
    use super::*;

    #[test]
    fn dragging_chat_grip_right_keeps_the_narrower_width() {
        let ctx = egui::Context::default();
        let width = std::cell::Cell::new(800.0_f32);
        let panel_rect = std::cell::Cell::new(egui::Rect::NOTHING);
        let frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 800.0))),
                events,
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let panel = egui::SidePanel::right("test_browser_chat")
                        .resizable(false).exact_width(width.get())
                        .show_inside(ui, |ui| {
                            let rect = ui.available_rect_before_wrap();
                            ui.allocate_rect(rect, egui::Sense::hover());
                        });
                    panel_rect.set(panel.response.rect);
                    if let Some(next) = browser_chat_resize_grip(ui, panel_rect.get(), 1200.0) {
                        width.set(next);
                    }
                    egui::CentralPanel::default().show_inside(ui, |_| {});
                });
            });
        };
        frame(vec![]);
        let start = egui::pos2(panel_rect.get().left() + 5.0, panel_rect.get().center().y);
        let end = egui::pos2(start.x + 350.0, start.y);
        frame(vec![egui::Event::PointerMoved(start), egui::Event::PointerButton {
            pos: start, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE,
        }]);
        frame(vec![egui::Event::PointerMoved(end)]);
        frame(vec![egui::Event::PointerButton {
            pos: end, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE,
        }]);
        frame(vec![]);
        assert!(width.get() < 500.0, "rightward drag should narrow the panel, got {}", width.get());
    }
}

fn render_page_tabs(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    let tabs = app.browser_tabs.clone();
    ui.horizontal_wrapped(|ui| {
        for (index, tab) in tabs.iter().enumerate() {
            let selected = index == app.browser_selected_tab;
            if ui
                .selectable_label(selected, browser_tab_label(&tab.title))
                .on_hover_text(&tab.url)
                .clicked()
            {
                app.browser_select_tab(index);
            }
            if ui
                .small_button("×")
                .on_hover_text("Close page tab")
                .clicked()
            {
                app.browser_close_tab(index);
                break;
            }
            if let Some(run) = app.browser_site_map.as_ref().filter(|run| run.tab_id == tab.id) {
                let marker = if run.state == "active" { "● map" } else if run.state == "paused" { "Ⅱ map" } else { "✓ map" };
                ui.small(marker).on_hover_text(format!("Site map {} for this tab: {} captured page(s).", run.state, run.pages.len()));
            }
        }
        if ui.button("+").on_hover_text("New browser tab").clicked() {
            app.browser_new_tab();
        }
        ui.separator();
        let label = if app.browser_ai_panel_open {
            "AI panel ✓"
        } else {
            "Show AI panel"
        };
        if ui.small_button(label).clicked() {
            app.browser_ai_panel_open = !app.browser_ai_panel_open;
            app.persist_browser_workspace();
        }
    });
}

fn render_browser_controls(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    let mut navigate = false;
    let protected_page = app.browser_current_tab_is_tainted();
    ui.horizontal(|ui| {
        if ui.button("←").on_hover_text("Back").clicked() {
            app.browser_send_command("back", "");
        }
        if ui.button("→").on_hover_text("Forward").clicked() {
            app.browser_send_command("forward", "");
        }
        if ui.button("↻").on_hover_text("Reload current page").clicked() {
            app.browser_send_command("reload", "");
        }
        if ui.button("⌂").on_hover_text("Open home page").clicked() {
            app.browser_address = "https://www.google.com/".to_string();
            navigate = true;
        }
        if ui.small_button("Fixture").on_hover_text("Open ChattyCog's local browser-interaction validation fixture.").clicked() {
            app.browser_open_interaction_fixture();
        }
        if ui.small_button("Map fixture").on_hover_text("Open a paced local same-origin site-map fixture for pause/resume validation.").clicked() {
            app.browser_open_map_fixture();
        }
        if ui.button("☆").on_hover_text("Bookmark current page").clicked() {
            app.browser_add_current_bookmark();
        }
        let bookmarks = app.browser_bookmarks.clone();
        ui.menu_button("Bookmarks", |ui| {
            if bookmarks.is_empty() {
                ui.small("No bookmarks yet.");
            }
            for bookmark in bookmarks {
                ui.horizontal(|ui| {
                    if ui.button(&bookmark.label).on_hover_text(&bookmark.url).clicked() {
                        app.browser_navigate(&bookmark.url);
                        ui.close_menu();
                    }
                    if ui.small_button("×").on_hover_text("Remove bookmark").clicked() {
                        app.browser_remove_bookmark(&bookmark.url);
                    }
                });
            }
        });
        let response = ui.add(
            egui::TextEdit::singleline(&mut app.browser_address)
                .hint_text("Search or enter address")
                .desired_width((ui.available_width() - 450.0).max(200.0)),
        );
        if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
            navigate = true;
        }
        if ui.button("Go").clicked() {
            navigate = true;
        }
        let map_state = app.browser_site_map.as_ref().map(|run| run.state.clone());
        let mapping = map_state.as_deref() == Some("active");
        let can_start = map_state.is_none() || map_state.as_deref() == Some("complete");
        if ui.add_enabled(can_start && !protected_page, egui::Button::new("Map this site")).on_hover_text("Opt-in only: same origin, bounded depth/pages, navigation inventory only; no page interaction. Disabled after private input reaches this tab.").clicked() {
            app.browser_start_site_map();
        }
        if mapping && ui.small_button("Stop map").on_hover_text("Stop future navigation; already captured workflow artifacts remain.").clicked() {
            app.browser_cancel_site_map();
        }
        if map_state.as_deref() == Some("paused") {
            if ui.small_button("Resume map").clicked() { app.browser_resume_site_map(); }
            if ui.small_button("Discard queue").on_hover_text("Keeps already captured workflow artifacts.").clicked() { app.browser_discard_site_map(); }
        }
        if map_state.as_deref() == Some("blocked_protected_input") {
            if ui.small_button("Discard blocked map queue").on_hover_text("Discards the blocked queue while preserving captured Sandbox artifacts and the tab's privacy protections.").clicked() { app.browser_discard_site_map(); }
        }
        if ui.add_enabled(!protected_page, egui::Button::new("Find on site…")).on_hover_text("Ask ChattyCog to find a likely destination in this site's saved map.").clicked() {
            app.browser_find_open = true;
        }
        if ui.add_enabled(!protected_page, egui::Button::new("View page")).on_hover_text("Disabled after private input reaches this tab.").clicked() {
            app.browser_request_page_view();
        }
        if ui.add_enabled(!protected_page, egui::Button::new("Interact…")).on_hover_text("Disabled after private input reaches this tab.").clicked() {
            app.browser_request_actionable_inspection();
        }
    });
    if navigate {
        let address = app.browser_address.clone();
        app.browser_navigate(&address);
    }
    ui.small(&app.browser_status);
    let active_tab_id = app.browser_tabs.get(app.browser_selected_tab).map(|tab| tab.id.clone());
    if active_tab_id.as_ref().is_some_and(|id| app.browser_navigation_failures.contains(id)) {
        ui.colored_label(egui::Color32::from_rgb(180, 80, 20), "Page could not be loaded. Check the page for details or try again.");
    }
    if let Some((tab_id, status)) = active_tab_id.as_ref().and_then(|id| app.browser_download_statuses.get(id).cloned().map(|status| (id.clone(), status))) {
        ui.horizontal_wrapped(|ui| {
            ui.label(status);
            if ui.small_button("Dismiss download status").clicked() { app.browser_download_statuses.remove(&tab_id); }
        });
    }
    if let Some((tab_id, status)) = active_tab_id.as_ref().and_then(|id| app.browser_protocol_statuses.get(id).cloned().map(|status| (id.clone(), status))) {
        ui.horizontal_wrapped(|ui| {
            ui.label(status);
            if ui.small_button("Dismiss external request status").clicked() { app.browser_protocol_statuses.remove(&tab_id); }
        });
    }
    if let Some((tab_id, event)) = active_tab_id.and_then(|id| app.browser_pending_policy_events.get(&id).cloned().map(|event| (id, event))) {
        ui.group(|ui| {
            ui.colored_label(egui::Color32::from_rgb(180, 80, 20), "Blocked website request");
            ui.small("Website-provided destinations can be malicious or misleading. Check the address carefully before allowing anything.");
            if !event.url.trim().is_empty() { ui.monospace(&event.url); }
            if event.truncated { ui.small("The destination is too long to display in full, so it cannot be allowed here."); }
            if !event.truncated && event.event == "popup_blocked" && (event.url.starts_with("https://") || event.url.starts_with("http://")) {
                if ui.button("Allow once in this tab").on_hover_text("Navigates the current tab to this blocked pop-up address. It does not create a separate browser window.").clicked() {
                    if app.browser_tabs.get(app.browser_selected_tab).is_some_and(|tab| tab.id == tab_id) {
                        app.browser_pending_policy_events.remove(&tab_id);
                        app.browser_navigate(&event.url);
                    }
                }
            } else if !event.truncated && event.event == "non_web_navigation_blocked" && super::external_browser_protocol_allowed(&event.url) {
                ui.small("Allowing this opens an application registered with your operating system. That application may receive the full address and act on it. Continue only if you trust the destination.");
                if ui.button("Open in system application once").clicked() && app.browser_tabs.get(app.browser_selected_tab).is_some_and(|tab| tab.id == tab_id) {
                    match super::open_external_browser_protocol(&event.url) {
                        Ok(()) => {
                            app.browser_pending_policy_events.remove(&tab_id);
                            app.browser_protocol_statuses.insert(tab_id.clone(), "The request was handed to the operating system. The external application controls what happens next.".to_string());
                        }
                        Err(error) => { app.browser_protocol_statuses.insert(tab_id.clone(), error.to_string()); }
                    }
                }
            } else {
                ui.small("This request has no safe in-browser allow path yet and remains blocked.");
            }
            if ui.small_button("Dismiss").clicked() { app.browser_pending_policy_events.remove(&tab_id); }
        });
    }
    if app.browser_site_map.as_ref().is_none_or(|run| run.state != "active") {
        ui.horizontal(|ui| {
            ui.small("Map bounds:");
            ui.add(egui::Slider::new(&mut app.browser_map_page_limit, 1..=50).text("pages"));
            ui.add(egui::Slider::new(&mut app.browser_map_depth_limit, 0..=3).text("depth"));
            ui.small("same origin only · navigation inventory only");
        });
    } else if let Some(run) = app.browser_site_map.as_ref() {
        ui.small(format!(
            "Active map: {} captured · {} queued · depth {} / {} · hard cap {} pages",
            run.pages.len(), run.queued.len(), run.active.as_ref().map(|item| item.depth).unwrap_or(0), run.max_depth, run.max_pages
        ));
    }
    if !app.browser_saved_site_maps.is_empty() {
        let count = app.browser_saved_site_maps.len();
        egui::CollapsingHeader::new(format!("Saved site maps ({count})"))
            .default_open(false)
            .show(ui, |ui| {
                ui.small("Maps are grouped by site. Removing a map from this list retains its Sandbox workflow artifacts.");
                let mut sites = std::collections::BTreeMap::<String, Vec<_>>::new();
                for map in app.browser_saved_site_maps.clone() {
                    sites.entry(map.origin.clone()).or_default().push(map);
                }
                egui::ScrollArea::vertical().id_salt("browser_saved_maps").max_height(300.0).show(ui, |ui| {
                    for (origin, maps) in sites {
                        egui::CollapsingHeader::new(format!("{} ({} map(s))", origin, maps.len()))
                            .id_salt((&origin, "site"))
                            .show(ui, |ui| {
                                for map in maps {
                                    let id = map.workflow_id.clone();
                                    let chosen = app.browser_last_site_map_workflow.as_deref() == Some(id.as_str());
                                    egui::CollapsingHeader::new(format!("{} — {} page(s) · {}", id, map.pages.len(), map.state))
                                        .id_salt((&id, "map"))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                if ui.button(if chosen { "Selected map" } else { "Select map" }).clicked() && !chosen {
                                                    app.browser_select_saved_map(&id);
                                                }
                                                let in_progress = app.browser_site_map.as_ref().is_some_and(|run| run.workflow_id == id && run.state != "complete");
                                                let confirm_id = ui.make_persistent_id((&id, "confirm_remove"));
                                                let confirming = ui.data(|data| data.get_temp::<bool>(confirm_id).unwrap_or(false));
                                                if confirming {
                                                    if ui.button("Confirm remove").on_hover_text("Removes this browser map; Sandbox workflow artifacts remain.").clicked() {
                                                        app.browser_delete_saved_map(&id);
                                                        ui.data_mut(|data| data.remove::<bool>(confirm_id));
                                                    }
                                                    if ui.button("Cancel").clicked() { ui.data_mut(|data| data.remove::<bool>(confirm_id)); }
                                                } else if ui.add_enabled(!in_progress, egui::Button::new("Remove map"))
                                                    .on_hover_text("Remove from the browser collection. Discard a paused queue first; Sandbox artifacts are retained.").clicked() {
                                                    ui.data_mut(|data| data.insert_temp(confirm_id, true));
                                                }
                                            });
                                            if chosen {
                                                if ui.small_button("Open durable map index").on_hover_text("Open the committed Markdown map artifact in Sandbox.").clicked() {
                                                    app.browser_open_site_map_index();
                                                }
                                                ui.small("Select up to five page inventories for one bounded AI analysis.");
                                                for page in &map.pages {
                                                    let mut selected = app.browser_site_map_selected.contains(&page.url);
                                                    if ui.checkbox(&mut selected, format!("{} — {} links", browser_tab_label(&page.title), page.links.len())).on_hover_text(&page.url).changed() {
                                                        if selected {
                                                            if app.browser_site_map_selected.len() < 5 { app.browser_site_map_selected.insert(page.url.clone()); }
                                                        } else { app.browser_site_map_selected.remove(&page.url); }
                                                    }
                                                }
                                                let selected = app.browser_site_map_selected.len();
                                                if ui.add_enabled(!app.is_generating && selected > 0, egui::Button::new(format!("Analyze {selected} selected page(s)"))).clicked() {
                                                    app.browser_analyze_selected_map_pages();
                                                }
                                            }
                                        });
                                }
                            });
                    }
                });
            });
    }
}
