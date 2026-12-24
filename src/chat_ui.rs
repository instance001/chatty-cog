use super::*;

pub(super) fn left_sidebar_chat(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.heading("Chat");
    ui.separator();
    ui.label("Hot memory and luke-warm context now live inside the main chat layout.");
    ui.small("Model selection and orchestrator settings live in the Models tab.");
    ui.add_space(8.0);
    if false && app.hot_memory.is_empty() {
        ui.label("(empty)");
    } else if false {
        ui.group(|ui| {
            for item in &app.hot_memory {
                ui.label(format!("* {item}"));
            }
        });
    }
    ui.horizontal(|ui| {
        if ui.button("Clear").clicked() {
            app.hot_memory.clear();
        }
        if ui.button("Pin current").clicked() {
            let last_user = app
                .messages
                .iter()
                .rev()
                .find(|m| m.role == Role::User)
                .map(|m| m.content.clone());
            if let Some(t) = last_user {
                push_hot_memory(app, format!("User intent: {}", one_line(&t, 120)));
            }
        }
    });

    ui.add_space(8.0);
    ui.small(
        "Use the Models tab for local/cloud model selection, presets, and orchestrator tuning.",
    );

    ui.separator();
    ui.add_enabled_ui(app.is_generating, |ui| {
        if ui.button("Stop current response").clicked() {
            app.stop_generation();
        }
    });

    ui.separator();
    if ui.button("Clear chat transcript").clicked() {
        app.pulse_ecg(18.0, "Cleared the chat transcript.");
        app.messages.retain(|m| m.role == Role::System);
        app.assistant_draft.clear();
        if let Some(bk) = &app.bookkeeper {
            bk.append(MemoryEvent {
                ts_unix_ms: now_unix_ms(),
                kind: MemoryKind::Cold,
                category: EventCategory::Module,
                source: "ui".to_string(),
                module: Some("chat".to_string()),
                event_type: Some("clear".to_string()),
                text: "Cleared chat".to_string(),
                tags: Vec::new(),
                entities: Vec::new(),
                payload_json: None,
            });
        }
    }
}

pub(super) fn render_chat_hot_memory_panel(
    ui: &mut egui::Ui,
    app: &mut ChattyCogApp,
    panel_height: f32,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_height(panel_height);
        ui.set_max_width(ui.available_width());
        ui.heading("Hot Memory");
        ui.add(
            egui::Label::new("Recent working cues that stay visible while the conversation moves.")
                .wrap(),
        );
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .id_salt("chat_hot_memory_scroll")
            .max_height((panel_height - 92.0).max(120.0))
            .auto_shrink([true, false])
            .show(ui, |ui| {
                if app.hot_memory.is_empty() {
                    ui.label("(empty)");
                } else {
                    for item in app.hot_memory.iter().rev() {
                        egui::Frame::none()
                            .fill(ui.visuals().faint_bg_color)
                            .rounding(egui::Rounding::same(6.0))
                            .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(item.as_str()).wrap());
                            });
                        ui.add_space(6.0);
                    }
                }
            });

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Clear").clicked() {
                app.hot_memory.clear();
            }
            if ui.button("Pin current").clicked() {
                let last_user = app
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == Role::User)
                    .map(|m| m.content.clone());
                if let Some(t) = last_user {
                    push_hot_memory(app, format!("User intent: {}", one_line(&t, 160)));
                }
            }
        });
    });
}

pub(super) fn render_chat_lukewarm_panel(
    ui: &mut egui::Ui,
    app: &mut ChattyCogApp,
    panel_height: f32,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.set_min_height(panel_height);
        ui.set_height(panel_height);
        ui.set_max_width(ui.available_width());
        ui.heading("Luke Warm");
        ui.add(
            egui::Label::new(
                "Rolling summary from the bookkeeper so longer sessions stay grounded.",
            )
            .wrap(),
        );
        ui.add_space(8.0);

        let text = if app.lukewarm_summary.trim().is_empty() {
            "(no summary yet)".to_string()
        } else {
            app.lukewarm_summary.clone()
        };

        let body_height = (panel_height - 64.0).max(160.0);
        egui::ScrollArea::vertical()
            .id_salt("chat_lukewarm_scroll")
            .max_height(body_height)
            .auto_shrink([true, false])
            .show(ui, |ui| {
                egui::Frame::none()
                    .fill(ui.visuals().extreme_bg_color)
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height((body_height - 12.0).max(120.0));
                        ui.add(egui::Label::new(text.as_str()).wrap());
                    });
            });
    });
}

pub(super) fn render_chat_ecg_window(ui: &mut egui::Ui, app: &ChattyCogApp) {
    let payload = app.ecg_window.payload();
    let desired_size = egui::vec2(208.0, 60.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, egui::Sense::hover());

    let surface = egui::Color32::from_rgb(238, 244, 248);
    let chart_surface = egui::Color32::from_rgb(247, 250, 252);
    let border = egui::Color32::from_rgb(152, 168, 182);
    let muted = ui.visuals().weak_text_color();
    let accent = if payload.current_percent >= 55.0 {
        egui::Color32::from_rgb(42, 146, 92)
    } else if payload.current_percent >= 20.0 {
        egui::Color32::from_rgb(88, 123, 168)
    } else {
        muted.gamma_multiply(0.9)
    };
    let state = if !payload.supported {
        "unsupported"
    } else if payload.available {
        "live"
    } else {
        "waiting"
    };

    ui.painter().rect(
        rect,
        egui::Rounding::same(8.0),
        surface,
        egui::Stroke::new(1.0, border),
    );

    let inner = rect.shrink2(egui::vec2(10.0, 8.0));
    let small_font = egui::TextStyle::Small.resolve(ui.style());
    let body_font = egui::TextStyle::Body.resolve(ui.style());
    let heading_font = egui::TextStyle::Button.resolve(ui.style());

    ui.painter().text(
        inner.left_top(),
        egui::Align2::LEFT_TOP,
        "ECG",
        heading_font,
        egui::Color32::from_rgb(74, 92, 112),
    );
    ui.painter().text(
        egui::pos2(inner.min.x + 34.0, inner.min.y + 2.0),
        egui::Align2::LEFT_TOP,
        state,
        small_font,
        muted.gamma_multiply(0.9),
    );
    ui.painter().text(
        inner.right_top(),
        egui::Align2::RIGHT_TOP,
        format!("{:.0}%", payload.current_percent),
        body_font,
        accent,
    );

    let chart_rect = egui::Rect::from_min_max(
        egui::pos2(inner.min.x, inner.min.y + 22.0),
        egui::pos2(inner.max.x, inner.max.y - 10.0),
    );
    ui.painter().rect_filled(
        chart_rect.expand2(egui::vec2(1.0, 2.0)),
        egui::Rounding::same(5.0),
        chart_surface,
    );
    ui.painter().line_segment(
        [
            egui::pos2(chart_rect.left(), chart_rect.bottom()),
            egui::pos2(chart_rect.right(), chart_rect.bottom()),
        ],
        egui::Stroke::new(1.0, border.gamma_multiply(0.6)),
    );

    let points = app
        .ecg_window
        .points(chart_rect.width(), chart_rect.height())
        .into_iter()
        .map(|point| egui::pos2(chart_rect.left() + point.x, chart_rect.top() + point.y))
        .collect::<Vec<_>>();

    if points.len() >= 2 {
        ui.painter()
            .add(egui::Shape::line(points, egui::Stroke::new(1.8, accent)));
    } else if let Some(point) = points.first() {
        ui.painter().circle_filled(*point, 2.0, accent);
    }

    response.on_hover_text(format!(
        "{}\nState: {}\n{}\nCurrent: {:.0}%",
        payload.label, state, payload.note, payload.current_percent
    ));
}

pub(super) fn chat_tab(ui: &mut egui::Ui, ctx: &egui::Context, app: &mut ChattyCogApp) {
    let mut send_now = false;
    egui::TopBottomPanel::top("chat_status").show_inside(ui, |ui| {
        render_chat_status_panel(ui, app);
    });

    if app.module_stage_draft_request_pending {
        app.module_stage_draft_request_pending = false;
        send_now = true;
    }
    egui::TopBottomPanel::bottom("chat_input").show_inside(ui, |ui| {
        render_chat_input_panel(ui, app, &mut send_now);
    });

    if app.browser_chat_dock_open {
        egui::SidePanel::right("chat_browser_dock")
            .resizable(true)
            .default_width(app.browser_chat_dock_width)
            .min_width(320.0)
            .max_width((ui.available_width() * 0.65).max(420.0))
            .show_inside(ui, |ui| {
                let width = ui.max_rect().width();
                if (app.browser_chat_dock_width - width).abs() > 0.5 {
                    app.browser_chat_dock_width = width;
                    app.persist_browser_workspace();
                }
                ui.horizontal(|ui| {
                    ui.heading("Browser");
                    if ui.small_button("Hide").clicked() { app.browser_chat_dock_open = false; app.persist_browser_workspace(); }
                });
                ui.small("Live selected Browser tab — the same session, controller, and authority.");
                ui.separator();
                let rect = ui.available_rect_before_wrap();
                let (rect, _) = ui.allocate_exact_size(rect.size(), egui::Sense::hover());
                ui.painter().rect_filled(rect, 0.0, egui::Color32::WHITE);
                ui.painter().rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::LIGHT_GRAY));
                app.set_browser_chat_dock_target(rect, ui.ctx().pixels_per_point());
            });
    }

    egui::CentralPanel::default().show_inside(ui, |ui| render_chat_columns(ui, app, false));

    render_module_stage_window(ctx, app);

    app.scroll_to_bottom = false;

    if send_now {
        chat_actions::handle_chat_send(ctx, app);
    }
}

/// The Browser workspace presents the same conversation and memory state with
/// independent layout and scroll positions for this presentation surface.
pub(super) fn browser_chat_mirror(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    app: &mut ChattyCogApp,
) {
    let mut send_now = false;
    ui.push_id("browser_chat_surface", |ui| {
        egui::TopBottomPanel::bottom("browser_chat_composer").show_inside(ui, |ui| {
            render_composer_row(ui, app, &mut send_now);
            if app.is_generating {
                ui.small("ChattyCog is generating. Use Interrupt before changing course.");
            }
        });
        let width = ui.available_width();
        let height = ui.available_height();
        egui::ScrollArea::vertical()
            .id_salt("browser_chat_layout_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.allocate_ui(egui::vec2(width, height.max(440.0)), |ui| {
                    ui.set_width(width);
                    render_chat_columns(ui, app, true);
                });
            });
    });
    app.scroll_to_bottom = false;
    if send_now {
        chat_actions::handle_chat_send(ctx, app);
    }
}

fn render_chat_status_panel(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            egui::Frame::none()
                .fill(ui.visuals().faint_bg_color)
                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.small(&app.runtime_status);
                        let (badge, color) = runtime_backend_summary(&app.runtime_status);
                        ui.colored_label(color, format!("[{badge}]"));
                        ui.small("Vulkan may still leave a few tensors on CPU.");
                    });
                });
            ui.add_space(4.0);
            render_chat_model_controls(ui, app);
            ui.add_space(4.0);
            render_chat_voice_summary(ui, app);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
            let browser_label = if app.browser_chat_dock_open { "Hide browser" } else { "Show browser" };
            if ui.small_button(browser_label).clicked() { app.browser_chat_dock_open = !app.browser_chat_dock_open; app.persist_browser_workspace(); }
            render_chat_ecg_window(ui, app);
        });
    });
    if app.sandbox_dir.is_some() {
        render_sandbox_quick_access(ui, app);
    }
    render_connected_module_controls(ui, app);
    if !app.sandbox_task_nudge.trim().is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("Task hint: {}", app.sandbox_task_nudge));
            if ui.button("Open task ledger").clicked() {
                app.open_default_sandbox_task_ledger();
            }
        });
    }
    if !app.sandbox_action_status.trim().is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("Sandbox: {}", app.sandbox_action_status));
        });
    }
}

fn render_connected_module_controls(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    let modules = app.module_registry.modules.clone();
    ui.horizontal_wrapped(|ui| {
        ui.small("Connect to module:");
        let selected_text = modules
            .iter()
            .find(|module| module.module_id == app.module_connect_selection)
            .map(|module| module.display_name.clone())
            .unwrap_or_else(|| "Select discovered module…".to_string());
        egui::ComboBox::from_id_salt("chat_connect_module")
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                for module in &modules {
                    let hosted = if module.visual_load.is_some() {
                        "hosted workspace"
                    } else {
                        "workspace"
                    };
                    ui.selectable_value(
                        &mut app.module_connect_selection,
                        module.module_id.clone(),
                        format!(
                            "{} — {hosted}; {}",
                            module.display_name,
                            module.compatibility_status().selector_note()
                        ),
                    );
                }
            });
        let selection = app.module_connect_selection.clone();
        if ui
            .add_enabled(
                !selection.trim().is_empty(),
                egui::Button::new("Connect"),
            )
            .on_hover_text("Open the module workspace and add bounded reference context to chat. This does not stage inputs or run the module.")
            .clicked()
        {
            app.connect_to_module(&selection);
        }
    });
    if !app.module_registry.discovery_errors.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                egui::Color32::from_rgb(190, 125, 45),
                format!(
                    "{} module{} need attention; valid modules remain available.",
                    app.module_registry.discovery_errors.len(),
                    if app.module_registry.discovery_errors.len() == 1 { "" } else { "s" }
                ),
            );
            for error in &app.module_registry.discovery_errors {
                ui.small(error);
            }
        });
    }

    let Some(module_id) = app.connected_module_id.clone() else {
        return;
    };
    let Some(module) = modules.iter().find(|module| module.module_id == module_id) else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.small(format!("Connected: {}", module.display_name));
        ui.small(module.compatibility_status().selector_note());
        if ui.button("Inspect module").clicked() {
            app.focus_connected_module();
        }
        if ui.button("Inspect & Learn").clicked() {
            app.inspect_connected_module_next();
        }
        if module.operation_capabilities.is_none()
            && ui
                .button("Draft handshake plug…")
                .on_hover_text("Create a Cog-owned review proposal from inspected manifest and HANDSHAKE.md evidence. It does not modify the module or declare capabilities.")
                .clicked()
        {
            app.draft_connected_module_handshake_plug();
        }
        if ui.button("Disconnect").clicked() {
            app.disconnect_module();
        }
        let staging = module
            .operation_capabilities
            .as_ref()
            .is_some_and(|capabilities| {
                capabilities.operations.iter().any(|operation| {
                    operation
                        .supported_actions
                        .contains(&chattycog_gui::module_operations::ModuleOperationAction::Stage)
                })
            });
        ui.small(if staging {
            "Module-side staging is declared. Reviewable staging remains separate from execution."
        } else {
            "Local preparation only. Module-side staging is not declared."
        });
        if let Some(observation) = app.module_state_notes.get(&module_id) {
            ui.small(format!("Live state: {observation}"));
        }
    });
    if module
        .operation_capabilities
        .as_ref()
        .is_some_and(|capabilities| {
            capabilities.operations.iter().any(|operation| {
                operation
                    .supported_actions
                    .contains(&chattycog_gui::module_operations::ModuleOperationAction::Stage)
            })
        })
    {
        if ui.button("Prepare inputs…").clicked() {
            app.module_stage_panel_open = true;
            match app.refresh_module_stage_live_queue() {
                Ok(Some(queue)) => {
                    app.module_stage_status = format!(
                        "Live module queue read: revision {}, {} item(s), {}.",
                        queue.revision,
                        queue.item_count,
                        if queue.dirty { "has saved module-side edits" } else { "clean" },
                    );
                }
                Ok(None) => {}
                Err(error) => {
                    app.module_stage_status = format!(
                        "Could not read live module queue yet: {error}. You can still prepare inputs; staging will retry live verification."
                    );
                }
            }
        }
    }
}

fn render_module_stage_window(ctx: &egui::Context, app: &mut ChattyCogApp) {
    if !app.module_stage_panel_open {
        return;
    }
    let Some(module_id) = app.connected_module_id.clone() else {
        app.module_stage_panel_open = false;
        return;
    };
    let Some(module_name) = app
        .module_registry
        .modules
        .iter()
        .find(|module| module.module_id == module_id)
        .map(|module| module.display_name.clone())
    else {
        app.module_stage_panel_open = false;
        return;
    };

    let mut open = app.module_stage_panel_open;
    egui::Window::new(format!("Prepare {module_name} inputs"))
        .id(egui::Id::new("module_stage_preparation_window"))
        .open(&mut open)
        .resizable(true)
        .default_width(640.0)
        .default_height(460.0)
        .show(ctx, |ui| {
            render_module_stage_controls(ui, app, &module_name)
        });
    app.module_stage_panel_open = open;
}

fn render_module_stage_controls(ui: &mut egui::Ui, app: &mut ChattyCogApp, module_name: &str) {
    ui.group(|ui| {
        ui.label(format!("Prepare inputs for {module_name}"));
        ui.small("Start with a sandbox task file. Cog drafts reviewable inputs; the module validates and owns its queue. Nothing here runs Generate.");
        let sandbox_files = app
            .sandbox_dir
            .as_deref()
            .map(list_sandbox_files)
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.label("Sandbox task:");
            let selected_label = if app.module_stage_source_path.trim().is_empty() {
                "Select sandbox task…".to_string()
            } else {
                app.module_stage_source_path.clone()
            };
            egui::ComboBox::from_id_salt("module_stage_sandbox_source_picker")
                .selected_text(selected_label)
                .width(260.0)
                .show_ui(ui, |ui| {
                    for path in &sandbox_files {
                        if let Some(dir) = app.sandbox_dir.as_deref()
                            && let Ok(rel) = path.strip_prefix(dir)
                        {
                            let rel = rel.to_string_lossy().replace('\\', "/");
                            ui.selectable_value(
                                &mut app.module_stage_source_path,
                                rel.clone(),
                                rel,
                            );
                        }
                    }
                });
            if ui
                .add_enabled(
                    !app.module_stage_source_path.trim().is_empty() && !app.is_generating,
                    egui::Button::new("Draft with Cog"),
                )
                .on_hover_text("Attach the selected sandbox task to a local Cog turn and draft inputs for review. This does not stage or execute anything.")
                .clicked()
            {
                app.request_module_stage_draft_from_sandbox();
            }
            if ui
                .add_enabled(
                    !app.module_stage_source_path.trim().is_empty(),
                    egui::Button::new("Use manual fallback"),
                )
                .on_hover_text("Seed an editable review template without asking Cog to interpret the task. You still create a proposal, approve its immutable snapshot, and explicitly stage it.")
                .clicked()
            {
                app.seed_manual_module_stage_review();
            }
        });
        ui.small("Cog's draft appears below for review. If a local model cannot produce a usable draft, use Manual fallback and write the reviewed payload yourself before preparing the durable proposal.");
        ui.label("Reviewed job payloads (JSON array):");
        let reviewed_jobs_response = ui.add(
            egui::TextEdit::multiline(&mut app.module_stage_jobs_json)
                .desired_rows(5)
                .hint_text("[ { ...module-specific reviewed job payload... } ]"),
        );
        if reviewed_jobs_response.changed() {
            app.module_stage_proposal = None;
            app.module_stage_snapshot = None;
            app.module_stage_approval = None;
            app.module_stage_status = "Reviewed payload changed. Create a fresh proposal before approval or staging.".to_string();
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Create review proposal").clicked() {
                app.prepare_module_stage_review();
            }
            if ui
                .add_enabled(
                    app.module_stage_proposal.is_some(),
                    egui::Button::new("Approve snapshot"),
                )
                .clicked()
            {
                app.approve_module_stage_review();
            }
            if let Some(queue) = app.module_stage_live_queue.clone() {
                ui.label(format!(
                    "Live queue: revision {} · {} item(s) · {}",
                    queue.revision,
                    queue.item_count,
                    if queue.dirty { "edited" } else { "clean" },
                ));
                if queue.dirty {
                    ui.checkbox(
                        &mut app.module_stage_confirm_dirty_replace,
                        "Replace dirty queue",
                    )
                    .on_hover_text("The module has saved user edits. Replacement requires this explicit confirmation.");
                } else {
                    app.module_stage_confirm_dirty_replace = false;
                }
            } else {
                ui.label("Queue revision:");
                ui.add(
                    egui::TextEdit::singleline(&mut app.module_stage_expected_revision)
                        .desired_width(44.0),
                );
                ui.checkbox(
                    &mut app.module_stage_confirm_dirty_replace,
                    "Replace dirty queue",
                )
                .on_hover_text("Required only when the module reports saved user edits in its staged queue.");
            }
            if ui.button("Refresh live queue").clicked() {
                match app.refresh_module_stage_live_queue() {
                    Ok(Some(queue)) => app.module_stage_status = format!(
                        "Live module queue read: revision {}, {} item(s), {}.",
                        queue.revision,
                        queue.item_count,
                        if queue.dirty { "has saved module-side edits" } else { "clean" },
                    ),
                    Ok(None) => app.module_stage_status = "This module does not publish optional reviewable-queue state; use its declared staging instructions.".to_string(),
                    Err(error) => app.module_stage_status = format!("Could not refresh live module queue: {error}"),
                }
            }
            if ui
                .add_enabled(
                    app.module_stage_snapshot.is_some() && app.module_stage_approval.is_some(),
                    egui::Button::new("Stage in module"),
                )
                .on_hover_text("Explicitly submits the approved snapshot for module-side validation and staging. It cannot execute generation.")
                .clicked()
            {
                app.submit_approved_module_stage();
            }
        });
        if let Some(proposal) = &app.module_stage_proposal {
            ui.small(format!(
                "Proposal {}: {} prepared job(s).",
                proposal.proposal_id,
                proposal.items.len()
            ));
        }
        if let Some(snapshot) = &app.module_stage_snapshot {
            ui.small(format!("Approved snapshot: {}", snapshot.snapshot_id));
        }
        if !app.module_stage_status.trim().is_empty() {
            ui.add(egui::Label::new(format!("Stage: {}", app.module_stage_status)).wrap());
        }
    });
}

fn render_chat_model_controls(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    if app.models_cache.is_empty() {
        app.models_cache = scan_ggufs(app.models_dir.as_deref());
    }
    let model_opts = build_hybrid_model_options_for_lane(
        app.models_dir.as_deref(),
        app.modules_dir.as_deref(),
        &app.prefs.cloud_models,
        ModelLane::Orchestrator,
    );
    let selected_hint = app.current_orchestrator_selection();
    let selected_label = selected_model_option_label(
        &model_opts,
        selected_hint.as_deref(),
        app.gguf_path
            .as_ref()
            .map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string())
            })
            .or_else(|| {
                selected_hint.as_ref().and_then(|selection| {
                    if let Some(ResolvedModelTarget::Cloud { target, .. }) =
                        app.resolve_model_selection(Some(selection), ModelLane::Orchestrator)
                    {
                        Some(target.display_name)
                    } else {
                        None
                    }
                })
            }),
    );

    ui.horizontal_wrapped(|ui| {
        ui.small("Model");
        ui.scope(|ui| {
            ui.set_min_width(260.0);
            if let Some(picked) = show_grouped_model_option_combo(
                ui,
                "chat_model_combo",
                selected_label,
                &model_opts,
                selected_hint.as_deref(),
            ) {
                app.set_active_chat_model_selection(picked);
            }
        });
        if ui.button("Open GGUF...").clicked() {
            let mut dialog = rfd::FileDialog::new().add_filter("GGUF", &["gguf"]);
            if let Some(dir) = &app.models_dir {
                dialog = dialog.set_directory(dir);
            }
            if let Some(path) = dialog.pick_file() {
                app.set_active_chat_model_path(Some(path));
            }
        }
        if ui.button("Refresh").clicked() {
            app.models_cache = scan_ggufs(app.models_dir.as_deref());
        }
        ui.small(format!("Reply cap: {} tokens", app.orch_max_tokens));
    });
    if let Some(path) = app.gguf_path.as_deref()
        && let Some(status) = selected_model_inline_status(
            path,
            app.model_runtime_issues
                .get(&path.to_string_lossy().to_string())
                .map(String::as_str),
        )
    {
        let vision_explanation = selected_model_vision_explanation(path);
        let runtime_issue = app
            .model_runtime_issues
            .get(&path.to_string_lossy().to_string())
            .cloned();
        let selected_chat_image = app
            .chat_selected_file
            .as_ref()
            .filter(|path| path.is_file() && path_looks_like_image(path))
            .cloned();
        let selected_sandbox_image = app
            .sandbox_selected
            .as_ref()
            .filter(|path| path.is_file() && path_looks_like_image(path))
            .cloned();
        let selected_image = selected_chat_image
            .clone()
            .or_else(|| selected_sandbox_image.clone());
        let vision_ready = selected_model_is_vision_ready(path);
        let selected_image_label = selected_image.as_ref().map(|image_path| {
            format_chat_selected_file_label(image_path, app.sandbox_dir.as_deref())
        });
        let selected_image_source = if selected_chat_image.is_some() {
            Some("chat selection")
        } else if selected_sandbox_image.is_some() {
            Some("sandbox selection")
        } else {
            None
        };
        ui.horizontal_wrapped(|ui| {
            ui.small("Selected:");
            ui.small(status);
            if let Some(label) = selected_image_label.as_deref() {
                let image_label_response = ui.small(format!("Image: {label}"));
                if let Some(image_path) = selected_image.as_ref() {
                    let texture_name = format!("chat_selected_preview_{}", image_path.display());
                    if let Some(texture) =
                        load_local_png_texture(ui.ctx(), image_path, &texture_name)
                    {
                        image_label_response.on_hover_ui(|ui| {
                            ui.set_max_width(220.0);
                            ui.small("Preview");
                            let size = texture.size_vec2();
                            let max = egui::vec2(200.0, 140.0);
                            let scale = (max.x / size.x).min(max.y / size.y).min(1.0);
                            ui.image((texture.id(), size * scale));
                        });
                    }
                }
                if let Some(source) = selected_image_source {
                    ui.small(format!("({source})"));
                }
                if ui.button("Open image").clicked() {
                    if let Some(image_path) = selected_image.as_ref() {
                        app.open_sandbox_file_and_focus_tab(image_path);
                    }
                }
            }
            let button = ui.add_enabled(
                vision_ready && selected_image.is_some() && !app.is_generating,
                egui::Button::new("Test vision"),
            );
            if button.clicked() {
                if let Some(image_path) = selected_image {
                    app.runtime_status = format!(
                        "Runtime: testing vision with {}.",
                        format_chat_selected_file_label(&image_path, app.sandbox_dir.as_deref())
                    );
                    app.start_multimodal_generation(
                        "Describe this image in a concise but useful paragraph.".to_string(),
                        image_path,
                    );
                }
            }
        });
        if let Some(explanation) = vision_explanation.as_deref() {
            ui.small(explanation);
        }
        if let Some(issue) = runtime_issue.as_deref() {
            ui.small(issue);
        }
        if !app.is_generating && !vision_ready {
            ui.small("Vision test unavailable: current model is not vision-ready.");
        } else if !app.is_generating
            && app
                .chat_selected_file
                .as_ref()
                .filter(|path| path.is_file() && path_looks_like_image(path))
                .is_none()
            && app
                .sandbox_selected
                .as_ref()
                .filter(|path| path.is_file() && path_looks_like_image(path))
                .is_none()
        {
            ui.small("Vision test needs a selected image file from the sandbox.");
        }
    }
}

fn render_chat_voice_summary(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.horizontal_wrapped(|ui| {
        if let Some(capsule) = app.active_orchestrator_capsule() {
            let preview = truncate_for_ui(&one_line(&capsule.text, 120), 72);
            ui.small(format!("Voice: {}", capsule.name));
            ui.small(format!("Preview: {preview}"));
            if ui.button("Use native voice").clicked() {
                app.prefs.active_orchestrator_capsule = None;
                app.prefs_status =
                    "Capsule deselected. ChattyCog native voice restored.".to_string();
            }
        } else {
            ui.small("Voice: native ChattyCog");
            ui.small("Capsule: none");
        }
    });
}

fn render_sandbox_quick_access(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.horizontal_wrapped(|ui| {
        ui.small("Sandbox quick access:");
        if ui.button("Open scratchpad").clicked() {
            if let Some(dir) = app.sandbox_dir.clone() {
                match ensure_default_sandbox_scratchpad_file(&dir) {
                    Ok(path) => app.open_sandbox_file_and_focus_tab(&path),
                    Err(err) => app.sandbox_status = format!("Scratchpad setup failed: {err}"),
                }
            }
        }
        if ui.button("Open ledger").clicked() {
            if let Some(dir) = app.sandbox_dir.clone() {
                match ensure_default_sandbox_task_ledger_file(&dir) {
                    Ok(path) => app.open_sandbox_file_and_focus_tab(&path),
                    Err(err) => app.sandbox_status = format!("Task ledger setup failed: {err}"),
                }
            }
        }
        let last_label = app
            .sandbox_last_working_path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| truncate_for_ui(&name.to_string_lossy(), 40))
            .unwrap_or_else(|| "none yet".to_string());
        let reopen_response = ui.add_enabled(
            app.sandbox_last_working_path.is_some(),
            egui::Button::new("Reopen last working file"),
        );
        if reopen_response.clicked() {
            app.reopen_last_sandbox_working_file();
        }
        ui.small(format!("Last: {last_label}"));
    });
}

fn render_chat_input_panel(ui: &mut egui::Ui, app: &mut ChattyCogApp, send_now: &mut bool) {
    ui.add_space(2.0);

    let live_task_nudge = if app.prefs.allow_sandbox_tool_requests {
        build_task_ledger_user_hint(&app.composer, app.sandbox_dir.as_deref())
    } else {
        None
    };
    if let Some(hint) = live_task_nudge {
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("Task hint: {hint}"));
        });
        ui.add_space(4.0);
    }

    render_sandbox_task_controls(ui, app);
    ui.add_space(4.0);

    render_remember_controls(ui, app);
    ui.add_space(4.0);

    chat_actions::sync_pending_sandbox_actions(app);
    if !app.pending_sandbox_actions.is_empty() {
        render_pending_sandbox_actions(ui, app);
        ui.add_space(4.0);
    }

    ui.horizontal_wrapped(|ui| {
        ui.checkbox(
            &mut app.networking_shared_chat_mirror_main_chat,
            "Mirror this chat into the shared room",
        );
        if app.networking_shared_chat_mirror_main_chat {
            ui.small(format!("Mode: {}", app.shared_chat_policy_summary()));
            if !app.shared_chat_local_ai_allowed() {
                ui.small("Local AI reply is currently disabled by room policy.");
            }
        }
    });

    render_composer_row(ui, app, send_now);
    if app.is_generating {
        ui.horizontal_wrapped(|ui| {
            ui.small(
                "Please wait: ChattyCog is still generating the current reply. Interrupt it if you want to change course before sending another message.",
            );
        });
    }
    ui.add_space(2.0);
}

fn render_remember_controls(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.group(|ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Remember");
            ui.small("Find past chat, inspect it, then choose whether to use selected excerpts with your next message.");
            let can_search = !app.composer.trim().is_empty() && !app.is_generating;
            if ui
                .add_enabled(can_search, egui::Button::new("Find matching past chat"))
                .on_hover_text("Search using the draft in the composer. This does not send the draft or use any past chat in your next message.")
                .clicked()
            {
                app.remember_current_input();
            }
            if app.remember_attached_context.is_some() {
                if ui
                    .button("Don't use with next message")
                    .on_hover_text("Remove the selected historical excerpts before you send the next message.")
                    .clicked()
                {
                    app.remember_attached_context = None;
                    app.remember_status =
                        "Selected history will not be used with the next message.".to_string();
                }
            }
        });
        ui.small("Find only: “Find past chat about [topic]. Don’t use it in my next message.”");
        ui.small("Use once: “Find past chat about [topic], then assign the selected result to my next input.”");

        if let Some(attachment) = &app.remember_attached_context {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!(
                    "Will be used with your next message only: {} selected historical excerpt(s).",
                    attachment.candidates.len()
                ));
                ui.small("It will not become current memory or stay active after that message.");
            });
        }

        if !app.remember_status.trim().is_empty() {
            ui.small(app.remember_status.clone());
        }

        if !app.remember_candidates.is_empty() {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.small(format!(
                    "Past-chat results for: {}",
                    truncate_for_ui(&app.remember_last_query, 120)
                ));
                if ui
                    .button("Use selected with next message")
                    .on_hover_text("Only ticked results are included when you send the draft. They are used once and then cleared.")
                    .clicked()
                {
                    app.attach_selected_remember_context();
                }
                if ui
                    .button("Close without using")
                    .on_hover_text("Close these results without adding any past chat to your next message.")
                    .clicked()
                {
                    app.cancel_remember_results();
                }
            });
            ui.small("Nothing is added to your next message until you tick a result and choose “Use selected with next message.”");

            egui::ScrollArea::vertical()
                .id_salt("remember_results_scroll")
                .max_height(260.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let candidates = app.remember_candidates.clone();
                    for candidate in candidates {
                        render_remember_candidate(ui, app, &candidate);
                        ui.add_space(6.0);
                    }
                });
        }
    });
}

fn render_remember_candidate(
    ui: &mut egui::Ui,
    app: &mut ChattyCogApp,
    candidate: &ColdMemoryCandidate,
) {
    egui::Frame::none()
        .fill(ui.visuals().faint_bg_color)
        .stroke(egui::Stroke::new(
            1.0,
            ui.visuals().widgets.noninteractive.bg_stroke.color,
        ))
        .rounding(egui::Rounding::same(6.0))
        .inner_margin(egui::Margin::symmetric(8.0, 6.0))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let mut selected = app.remember_selected_ids.contains(&candidate.id);
                if ui.checkbox(&mut selected, "").changed() {
                    if selected {
                        app.remember_selected_ids.insert(candidate.id.clone());
                    } else {
                        app.remember_selected_ids.remove(&candidate.id);
                    }
                }
                ui.small("Use next");
                ui.strong(&candidate.title);
                ui.small(format!("score {:.3}", candidate.score));
                ui.small(format!(
                    "events {}..={}",
                    candidate.provenance.context_start_event_index,
                    candidate.provenance.context_end_event_index
                ));
            });
            render_remember_candidate_recall_strip(ui, candidate);
            render_remember_candidate_atlas_context(ui, candidate);
            ui.add(egui::Label::new(candidate.preview.as_str()).wrap());
            ui.small(format!(
                "Why surfaced: {}",
                candidate.recall_trace.ui_label()
            ));
            if let Some(summary) = app.remember_prior_feedback.get(&candidate.id) {
                ui.small(summary.clone());
            }
            ui.horizontal_wrapped(|ui| {
                ui.small("Mark:");
                for feedback in [
                    ColdMemoryCandidateFeedback::Stale,
                    ColdMemoryCandidateFeedback::Misleading,
                    ColdMemoryCandidateFeedback::Noise,
                ] {
                    let feedback_key = format!("{}:{}", candidate.id, feedback.as_str());
                    let already_marked = app.remember_feedback_marked.contains(&feedback_key);
                    if ui
                        .add_enabled(
                            !already_marked,
                            egui::Button::new(feedback.display_label()),
                        )
                        .on_hover_text(
                            "Record recall-quality feedback without changing cold logs, buckets, atlas records, or context.",
                        )
                        .clicked()
                    {
                        app.mark_remember_candidate_feedback(&candidate.id, feedback);
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                let is_open = app.remember_expanded_ids.contains(&candidate.id);
                let label = if is_open {
                    "Hide exact payload"
                } else {
                    "Show exact payload"
                };
                if ui
                    .button(label)
                    .on_hover_text("Show the exact past-chat excerpt that would be included only if you choose to use this result with your next message.")
                    .clicked()
                {
                    if is_open {
                        app.remember_expanded_ids.remove(&candidate.id);
                    } else {
                        app.remember_expanded_ids.insert(candidate.id.clone());
                    }
                }
                ui.small(format!(
                    "Matched event {} in {}",
                    candidate.provenance.matched_event_index,
                    candidate.provenance.log_path.display()
                ));
            });
            if app.remember_expanded_ids.contains(&candidate.id) {
                ui.add_space(4.0);
                ui.small("Exact past-chat excerpt. It is used only if you tick this result and choose “Use selected with next message.”");
                let mut payload = candidate.context_block.clone();
                egui::ScrollArea::vertical()
                    .id_salt(("remember_payload", candidate.id.as_str()))
                    .max_height(180.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut payload)
                                .desired_rows(8)
                                .code_editor()
                                .interactive(false),
                        );
                    });
            }
        });
}

fn render_remember_candidate_recall_strip(ui: &mut egui::Ui, candidate: &ColdMemoryCandidate) {
    ui.horizontal_wrapped(|ui| {
        ui.small(format!(
            "Lane: {}",
            candidate.recall_trace.lane.display_label()
        ));
        if candidate.recall_trace.lane == ColdMemoryRecallLane::ColdAtlas {
            if let Some(atlas_title) = candidate.recall_trace.bucket_label.as_deref() {
                ui.small(format!("Atlas: {atlas_title}"));
            }
            if let Some(atlas_id) = candidate.recall_trace.bucket_id.as_deref() {
                ui.small(format!("Atlas id: {atlas_id}"));
            }
        } else {
            if let Some(bucket_label) = candidate.recall_trace.bucket_label.as_deref() {
                ui.small(format!("Bucket: {bucket_label}"));
            }
            if let Some(bucket_id) = candidate.recall_trace.bucket_id.as_deref() {
                ui.small(format!("Bucket id: {bucket_id}"));
            }
            if let Some(placement_id) = candidate.recall_trace.placement_id.as_deref() {
                ui.small(format!("Placement: {}", truncate_for_ui(placement_id, 80)));
            }
        }
    });
    ui.small("Past-chat result only. It is not used unless you tick it and choose “Use selected with next message.”");
}

fn render_remember_candidate_atlas_context(ui: &mut egui::Ui, candidate: &ColdMemoryCandidate) {
    let Some(atlas) = candidate.recall_trace.atlas.as_ref() else {
        return;
    };
    ui.group(|ui| {
        ui.horizontal_wrapped(|ui| {
            ui.small(format!("Atlas status: {}", atlas.status));
            ui.small(format!(
                "confidence {:.2} ({})",
                atlas.confidence_score, atlas.confidence_label
            ));
            ui.small(format!("evidence ref {}", atlas.evidence_index + 1));
        });
        ui.small(format!("Atlas scope: {}", atlas.scope));
        ui.add(egui::Label::new(format!("Atlas summary: {}", atlas.summary)).wrap());
        ui.small(
            "Atlas summary explains why this surfaced. It is not the exact payload that will be injected.",
        );
    });
}

fn render_sandbox_task_controls(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.group(|ui| {
        let sandbox_mode_available =
            app.prefs.allow_sandbox_tool_requests && app.sandbox_dir.is_some();
        let sandbox_files = app
            .sandbox_dir
            .as_deref()
            .map(list_sandbox_files)
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut app.sandbox_task_enabled, "Sandbox task");
            ui.small("Mark this turn as a sandbox file request so the model skips the guesswork.");
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Sandbox file:");
            ui.add_enabled_ui(sandbox_mode_available, |ui| {
                let selected_label = if app.sandbox_task_path.trim().is_empty() {
                    "Select sandbox file...".to_string()
                } else {
                    app.sandbox_task_path.clone()
                };
                egui::ComboBox::from_id_salt("chat_sandbox_task_picker")
                    .selected_text(selected_label)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for path in &sandbox_files {
                            if let Some(dir) = app.sandbox_dir.as_deref() {
                                let rel = path
                                    .strip_prefix(dir)
                                    .unwrap_or(path)
                                    .to_string_lossy()
                                    .replace('\\', "/");
                                if ui
                                    .selectable_label(app.sandbox_task_path == rel, &rel)
                                    .clicked()
                                {
                                    app.sandbox_task_path = rel;
                                }
                            }
                        }
                    });
                if ui
                    .add_enabled(
                        app.sandbox_selected.is_some(),
                        egui::Button::new("Use open file"),
                    )
                    .clicked()
                {
                    if let (Some(dir), Some(path)) =
                        (app.sandbox_dir.as_deref(), app.sandbox_selected.as_ref())
                    {
                        if let Ok(rel) = path.strip_prefix(dir) {
                            app.sandbox_task_path = rel.to_string_lossy().replace('\\', "/");
                            app.chat_selected_file = Some(path.clone());
                            let file_label = format_chat_selected_file_label(path, app.sandbox_dir.as_deref());
                            app.runtime_status = if path_looks_like_image(path) {
                                format!("Runtime: selected image {file_label} for the next multimodal turn.")
                            } else {
                                format!("Runtime: selected file {file_label} for the next turn.")
                            };
                        }
                    }
                }
            });
        });
        if let Some(path) = app.chat_selected_file.clone() {
            let file_label = format_chat_selected_file_label(&path, app.sandbox_dir.as_deref());
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("Using selected file on next send: {file_label}"));
                if ui.button("Clear file").clicked() {
                    app.chat_selected_file = None;
                    app.runtime_status = "Runtime: cleared selected file for chat.".to_string();
                }
            });
        }
        if app.sandbox_task_enabled {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_enabled_ui(sandbox_mode_available, |ui| {
                    ui.selectable_value(
                        &mut app.sandbox_task_intent,
                        SandboxTaskIntent::Create,
                        "Create file",
                    );
                    ui.selectable_value(
                        &mut app.sandbox_task_intent,
                        SandboxTaskIntent::Edit,
                        "Edit file",
                    );
                });
                ui.label("Target:");
                let response = ui.add_enabled(
                    sandbox_mode_available,
                    egui::TextEdit::singleline(&mut app.sandbox_task_path)
                        .hint_text("notes/request.md")
                        .desired_width(220.0),
                );
                if response.changed() {
                    app.sandbox_task_path =
                        normalize_sandbox_task_path_input(&app.sandbox_task_path);
                }
            });
            let normalized_path = normalize_sandbox_task_path_input(&app.sandbox_task_path);
            if app.sandbox_task_path != normalized_path {
                app.sandbox_task_path = normalized_path.clone();
            }
            if !sandbox_mode_available {
                ui.small(
                    "Sandbox task mode needs `Allow sandbox tool requests` enabled and a live `Chatty_Sandbox/` folder.",
                );
            } else if normalized_path.is_empty() {
                ui.small("Enter a sandbox target path for this task.");
            } else if let Err(err) = if sandbox_rel_path_looks_like_image(&normalized_path) {
                sandbox_ai_read_guard(&normalized_path)
            } else {
                sandbox_ai_text_guard(&normalized_path)
            } {
                ui.small(format!("Sandbox path blocked: {err}"));
            } else {
                let action_summary = if sandbox_rel_path_looks_like_image(&normalized_path) {
                    "inspect"
                } else {
                    app.sandbox_task_intent.summary_verb()
                };
                ui.small(format!(
                    "This turn will explicitly tell the AI to {action_summary} `Chatty_Sandbox/{}`.",
                    normalized_path
                ));
            }
        } else if !sandbox_mode_available {
            ui.small(
                "Sandbox picker needs `Allow sandbox tool requests` enabled and a live `Chatty_Sandbox/` folder.",
            );
        }
    });
}

fn render_pending_sandbox_actions(ui: &mut egui::Ui, app: &mut ChattyCogApp) {
    ui.group(|ui| {
        ui.label("Pending sandbox actions (requires approval):");
        for action in &app.pending_sandbox_actions {
            render_pending_sandbox_action(ui, action);
        }
        ui.horizontal(|ui| {
            if ui.button("Seed ledger from current prompt").clicked() {
                app.seed_default_sandbox_task_ledger_from_context();
            }
            if ui.button("Defer actions").clicked() {
                app.defer_pending_sandbox_actions();
            }
            if ui.button("Preload + Continue").clicked() {
                app.preload_sandbox_and_continue();
            }
            if ui.button("Approve").clicked() {
                app.apply_pending_sandbox_actions(false);
            }
            if ui.button("Approve + Continue").clicked() {
                app.apply_pending_sandbox_actions(true);
            }
            if ui.button("Reject").clicked() {
                chat_actions::reject_pending_sandbox_actions(app);
            }
        });
    });
}

fn render_pending_sandbox_action(ui: &mut egui::Ui, action: &SandboxAction) {
    match action {
        SandboxAction::Write { path, .. } => ui.label(format!("- write: {path}")),
        SandboxAction::Append { path, .. } => ui.label(format!("- append: {path}")),
        SandboxAction::Read { path } => ui.label(format!("- read: {path}")),
        SandboxAction::ReadRange {
            path,
            offset,
            max_chars,
        } => ui.label(format!("- read range: {path} @ {offset} ({max_chars} chars)")),
        SandboxAction::List => ui.label("- list".to_string()),
        SandboxAction::Preload {
            paths,
            include_list,
            include_scratchpad,
            include_ledger,
            note,
        } => {
            let mut parts = Vec::new();
            if *include_list {
                parts.push("list".to_string());
            }
            if *include_scratchpad {
                parts.push("scratchpad".to_string());
            }
            if *include_ledger {
                parts.push("task ledger".to_string());
            }
            if !paths.is_empty() {
                parts.push(format!("files: {}", paths.join(", ")));
            }
            if !note.trim().is_empty() {
                parts.push(format!("note: {}", note));
            }
            ui.label(format!("- preload: {}", parts.join(" | ")))
        }
        SandboxAction::Ledger {
            status,
            current_task,
            next_step,
            open_questions,
            files_touched,
            ..
        } => {
            let mut parts = vec![format!("status: {}", status.trim())];
            if !current_task.trim().is_empty() {
                parts.push(format!(
                    "task: {}",
                    truncate_for_ui(current_task.trim(), 80)
                ));
            }
            if !next_step.trim().is_empty() {
                parts.push(format!("next: {}", truncate_for_ui(next_step.trim(), 80)));
            }
            if !open_questions.is_empty() {
                parts.push(format!("questions: {}", open_questions.len()));
            }
            if !files_touched.is_empty() {
                parts.push(format!("files: {}", files_touched.join(", ")));
            }
            ui.label(format!("- ledger: {}", parts.join(" | ")))
        }
    };
}

fn render_composer_row(ui: &mut egui::Ui, app: &mut ChattyCogApp, send_now: &mut bool) {
    ui.horizontal(|ui| {
        let paused = app.orch_freeze_pending || matches!(&app.tab, Tab::Module(_));
        let waiting_for_reply = app.is_generating;
        let composer_enabled = !paused && !waiting_for_reply;
        let action_button_width = 140.0;
        let composer_width = (ui.available_width() - action_button_width).max(80.0);
        let composer_id = egui::Id::new("chat_composer");
        let input = ui.add_enabled_ui(composer_enabled, |ui| {
            ui.add_sized(
                [composer_width, 56.0],
                egui::TextEdit::multiline(&mut app.composer)
                    .id(composer_id)
                    .hint_text(if paused {
                        "Orchestrator paused (module active)..."
                    } else if waiting_for_reply {
                        "Please wait for the current reply to finish or press Interrupt..."
                    } else {
                        "Type a message...  Enter sends, Shift+Enter adds a new line."
                    })
                    .desired_rows(2)
                    .desired_width(composer_width),
            )
        });
        let composer_response = input.inner;
        let restore_focus = composer_enabled
            && app.composer_had_focus_last_frame
            && composer_response.lost_focus()
            && !composer_response.has_focus()
            && ui.ctx().memory(|mem| mem.focused().is_none())
            && !ui.input(|i| i.pointer.any_pressed() || i.key_pressed(egui::Key::Tab));
        if restore_focus {
            ui.ctx().memory_mut(|mem| mem.request_focus(composer_id));
        }
        app.composer_had_focus_last_frame =
            composer_enabled && (composer_response.has_focus() || restore_focus);

        if composer_response.has_focus()
            && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift)
        {
            *send_now = true;
        }

        ui.add_enabled_ui(!waiting_for_reply && !paused, |ui| {
            if ui.button("Send").clicked() {
                *send_now = true;
            }
        });
        ui.add_enabled_ui(waiting_for_reply, |ui| {
            if ui.button("Interrupt").clicked() {
                app.stop_generation();
            }
        });
    });
}

fn render_chat_columns(ui: &mut egui::Ui, app: &mut ChattyCogApp, mirror: bool) {
    let panel_height = ui.available_height().max(0.0);
    // The connected-module preparation panel can legitimately be tall. Keep
    // the transcript usable instead of forcing three minimum-height columns
    // into the remaining space and letting them collide with the composer.
    if panel_height < 440.0 {
        render_chat_transcript(ui, app, panel_height.max(150.0));
        return;
    }
    let gap = 10.0;
    let total_width = ui.available_width();
    let min_side_width = 200.0;
    let max_side_width = 320.0;
    let min_center_width = 320.0;
    let min_total_for_three = (min_side_width * 2.0) + min_center_width + (gap * 2.0);

    if total_width < min_total_for_three {
        render_chat_columns_stacked(ui, app, panel_height, gap);
        return;
    }

    let left_width = ((total_width - min_center_width - (gap * 2.0)) * 0.5)
        .clamp(min_side_width, max_side_width);
    let max_right_width = (total_width - left_width - min_center_width - (gap * 2.0))
        .clamp(min_side_width, max_side_width);
    let desired_right_width = app
        .prefs
        .chat_right_panel_width
        .clamp(min_side_width, max_right_width);
    if !mirror && (app.prefs.chat_right_panel_width - desired_right_width).abs() > f32::EPSILON {
        app.prefs.chat_right_panel_width = desired_right_width;
    }
    let previous_spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.x = gap;

    egui::SidePanel::right(ui.make_persistent_id("chat_lukewarm_panel"))
        .resizable(true)
        .default_width(desired_right_width)
        .min_width(min_side_width)
        .max_width(max_right_width)
        .show_inside(ui, |ui| {
            let measured_width = ui.max_rect().width().clamp(min_side_width, max_right_width);
            if !mirror && (app.prefs.chat_right_panel_width - measured_width).abs() > 0.5 {
                app.prefs.chat_right_panel_width = measured_width;
                app.persist_chat_layout_prefs();
            }
            ui.set_min_height(panel_height);
            render_chat_lukewarm_panel(ui, app, panel_height);
        });

    egui::SidePanel::left(ui.make_persistent_id("chat_hot_memory_panel"))
        .resizable(false)
        .exact_width(left_width)
        .show_inside(ui, |ui| {
            ui.set_min_height(panel_height);
            render_chat_hot_memory_panel(ui, app, panel_height);
        });

    egui::CentralPanel::default().show_inside(ui, |ui| {
        ui.set_min_height(panel_height);
        render_chat_transcript(ui, app, panel_height);
    });

    ui.spacing_mut().item_spacing = previous_spacing;
}

fn render_chat_columns_stacked(
    ui: &mut egui::Ui,
    app: &mut ChattyCogApp,
    panel_height: f32,
    gap: f32,
) {
    let top_panel_height = (panel_height * 0.40).clamp(220.0, 360.0);
    let bottom_panel_height = (panel_height - top_panel_height - gap).max(260.0);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), top_panel_height),
        egui::Layout::left_to_right(egui::Align::Min),
        |ui| {
            let half_gap = gap * 0.5;
            let side_width = ((ui.available_width() - half_gap) * 0.5).max(0.0);
            ui.allocate_ui_with_layout(
                egui::vec2(side_width, top_panel_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(side_width);
                    ui.set_max_width(side_width);
                    render_chat_hot_memory_panel(ui, app, top_panel_height);
                },
            );
            ui.add_space(half_gap);
            ui.allocate_ui_with_layout(
                egui::vec2(side_width, top_panel_height),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(side_width);
                    ui.set_max_width(side_width);
                    render_chat_lukewarm_panel(ui, app, top_panel_height);
                },
            );
        },
    );

    ui.add_space(gap);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), bottom_panel_height),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(ui.available_width());
            ui.set_max_width(ui.available_width());
            render_chat_transcript(ui, app, bottom_panel_height);
        },
    );
}

fn render_chat_transcript(ui: &mut egui::Ui, app: &mut ChattyCogApp, panel_height: f32) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            let transcript_width = ui.available_width();
            ui.set_width(transcript_width);
            ui.set_max_width(transcript_width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            ui.heading("Chat");
            ui.add_space(6.0);
            egui::ScrollArea::vertical()
                .id_salt("chat_scroll")
                .stick_to_bottom(app.scroll_to_bottom)
                .hscroll(false)
                .max_width(transcript_width)
                .min_scrolled_width(0.0)
                .auto_shrink([false, true])
                .max_height(panel_height - 24.0)
                .show(ui, |ui| {
                    let scroll_width = ui.available_width();
                    ui.set_width(scroll_width);
                    ui.set_max_width(scroll_width);
                    ui.set_min_width(scroll_width);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    for msg in &app.messages {
                        message_bubble(ui, msg);
                    }
                    if app.is_generating && app.browser_find_pending.is_none() && !app.assistant_draft.is_empty() {
                        let (visible, thinking) = split_assistant_output(&app.assistant_draft);
                        message_bubble(
                            ui,
                            &Message {
                                role: Role::Assistant,
                                content: visible,
                                thinking,
                            },
                        );
                    }
                });
        });
}

pub(super) fn message_bubble(ui: &mut egui::Ui, msg: &Message) {
    let (label, color, fill) = match msg.role {
        Role::System => (
            "SYSTEM",
            egui::Color32::from_gray(120),
            egui::Color32::from_rgb(246, 246, 246),
        ),
        Role::User => (
            "YOU",
            egui::Color32::from_rgb(30, 80, 180),
            egui::Color32::from_rgb(240, 246, 255),
        ),
        Role::Assistant => (
            "ASSISTANT",
            egui::Color32::from_rgb(20, 120, 60),
            egui::Color32::from_rgb(244, 250, 245),
        ),
    };

    let width = ui.available_width().max(0.0);
    ui.allocate_ui_with_layout(
        egui::vec2(width, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            ui.set_min_width(width);
            ui.set_max_width(width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            egui::Frame::none()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.45)))
                .rounding(egui::Rounding::same(6.0))
                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    let bubble_width = ui.available_width().max(0.0);
                    ui.set_width(bubble_width);
                    ui.set_min_width(bubble_width);
                    ui.set_max_width(bubble_width);
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.horizontal(|ui| {
                        ui.colored_label(color, label);
                    });
                    ui.allocate_ui_with_layout(
                        egui::vec2(bubble_width, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(bubble_width);
                            ui.set_min_width(bubble_width);
                            ui.set_max_width(bubble_width);
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            ui.add(
                                egui::Label::new(msg.content.as_str())
                                    .wrap_mode(egui::TextWrapMode::Wrap),
                            );
                        },
                    );
                    if matches!(msg.role, Role::Assistant) {
                        if let Some(thinking) = msg
                            .thinking
                            .as_deref()
                            .filter(|value| !value.trim().is_empty())
                        {
                            ui.add_space(4.0);
                            let toggle_id = ui.make_persistent_id((
                                "assistant_thinking_toggle",
                                msg.content.as_str(),
                                thinking,
                            ));
                            let is_open = ui.ctx().data_mut(|data| {
                                data.get_persisted::<bool>(toggle_id).unwrap_or(false)
                            });
                            let label = if is_open {
                                if msg.content.trim().is_empty() {
                                    "Hide thinking (live)"
                                } else {
                                    "Hide thinking"
                                }
                            } else if msg.content.trim().is_empty() {
                                "Show thinking (live)"
                            } else {
                                "Show thinking"
                            };
                            egui::Frame::none()
                                .fill(ui.visuals().faint_bg_color)
                                .stroke(egui::Stroke::new(
                                    1.0,
                                    ui.visuals().widgets.noninteractive.bg_stroke.color,
                                ))
                                .rounding(egui::Rounding::same(6.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        let chevron = if is_open { "v" } else { ">" };
                                        let response = ui.add(
                                            egui::Button::new(format!("{chevron} {label}"))
                                                .frame(false),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.small(
                                                    egui::RichText::new("Reasoning trace")
                                                        .weak()
                                                        .monospace(),
                                                );
                                            },
                                        );
                                        if response.clicked() {
                                            ui.ctx().data_mut(|data| {
                                                data.insert_persisted(toggle_id, !is_open);
                                            });
                                        }
                                    });
                                });
                            if is_open {
                                ui.add_space(4.0);
                                egui::ScrollArea::vertical()
                                    .id_salt(("assistant_thinking", msg.content.as_str()))
                                    .hscroll(false)
                                    .max_width(bubble_width)
                                    .min_scrolled_width(0.0)
                                    .auto_shrink([false, true])
                                    .max_height(220.0)
                                    .show(ui, |ui| {
                                        let thinking_width = ui.available_width().max(0.0);
                                        ui.set_width(thinking_width);
                                        ui.set_min_width(thinking_width);
                                        ui.set_max_width(thinking_width);
                                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(thinking_width, 0.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| {
                                                ui.set_width(thinking_width);
                                                ui.set_min_width(thinking_width);
                                                ui.set_max_width(thinking_width);
                                                ui.style_mut().wrap_mode =
                                                    Some(egui::TextWrapMode::Wrap);
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(thinking).monospace(),
                                                    )
                                                    .wrap_mode(egui::TextWrapMode::Wrap),
                                                );
                                            },
                                        );
                                    });
                            }
                        }
                    }
                });
        },
    );
    ui.add_space(6.0);
}

pub(super) fn runtime_backend_summary(status: &str) -> (&'static str, egui::Color32) {
    let lower = status.to_ascii_lowercase();
    if lower.contains("runtime error")
        || lower.contains("fallback failed")
        || lower.contains("load error")
    {
        ("Runtime issue", egui::Color32::from_rgb(170, 40, 40))
    } else if lower.contains("vulkan") {
        ("GPU path active", egui::Color32::from_rgb(25, 110, 70))
    } else if lower.contains("cpu") {
        ("CPU path active", egui::Color32::from_rgb(140, 95, 20))
    } else {
        ("Runtime ready", egui::Color32::from_rgb(50, 90, 150))
    }
}
