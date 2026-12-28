//! Headless workspace interaction only; no native clipboard, dialog or IME certification.
use super::*;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{Bounds, TestAppContext, WindowBounds, WindowOptions, px, size};

#[gpui_kit::test]
fn wheel_inside_populated_queue_stays_inside_at_its_edge(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(640.)),
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| TrialWorkspace::new(window, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, cx| {
        let queue = view.update(cx, |this, cx| {
            for index in 0..8 {
                this.accept_import(ImportEvent::File {
                    path: format!("{index}.mp4").into(),
                    root: None,
                    info: MediaInfo {
                        has_video: true,
                        ..Default::default()
                    },
                });
            }
            cx.notify();
            this.queue_scroll.0.borrow().base_handle.clone()
        });
        window.render_frame(cx);
        let start = queue.bounds().top();
        let down = gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1200.)));
        for row in [2_u64, 9] {
            window.scroll(("remove", row), down, cx);
            assert!(queue.offset().y < px(0.));
            assert_eq!(queue.bounds().top(), start);
        }
        // In Scheme A (sidebar + center stage + rightmost Parameters Inspector), the file queue
        // and the inspector body scroll independently while the inspector header stays sticky.
        let header_top_before = window.find("trial-reset-params").bounds().top();
        let format_top_before = window.find("trial-media-format").bounds().top();
        window.scroll("trial-media-format", down, cx);
        assert_eq!(queue.bounds().top(), start);
        assert_eq!(
            window.find("trial-reset-params").bounds().top(),
            header_top_before
        );
        assert!(window.find("trial-media-format").bounds().top() < format_top_before);
    })
    .unwrap();
}

#[gpui_kit::test]
fn removing_selected_row_advances_selection_to_neighbor(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| TrialWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            for name in ["a.mp4", "b.mp4", "c.mp4"] {
                this.accept_import(ImportEvent::File {
                    path: name.into(),
                    root: None,
                    info: MediaInfo {
                        has_video: true,
                        ..Default::default()
                    },
                });
            }
            let ids: Vec<u64> = this.rows.iter().map(|r| r.id).collect();
            this.select(ids[1], window, cx);
            assert_eq!(this.selected, Some(ids[1]));
            // Removing middle selected row advances to next row (c.mp4)
            this.remove(ids[1], window, cx);
            assert_eq!(this.selected, Some(ids[2]));
            // Removing last selected row falls back to previous row (a.mp4)
            this.remove(ids[2], window, cx);
            assert_eq!(this.selected, Some(ids[0]));
            // Removing final row clears selection to defaults
            this.remove(ids[0], window, cx);
            assert_eq!(this.selected, None);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn workflow_toggle_stays_reachable_in_the_single_column(cx: &mut TestAppContext) {
    let (handle, _) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(900.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |window, cx| cx.new(|cx| TrialWorkspace::new(window, cx)),
        )
        .unwrap()
    });
    let (top, collapsed_width) = cx
        .update_window(handle, |_, window, app| {
            window.render_frame(app);
            let top = window.find("trial-toggle-workflow").bounds().top();
            let width = window.find("trial-media").bounds().size.width;
            window.click("trial-toggle-workflow", app);
            window.render_frame(app);
            (top, width)
        })
        .unwrap();
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        assert!(window.find("trial-media").bounds().size.width > collapsed_width);
        let expanded = window.find("trial-toggle-workflow").bounds();
        assert!(expanded.top() >= top && expanded.bottom() < px(200.));
        window.click("trial-toggle-workflow", app);
        window.render_frame(app);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        assert_eq!(
            window.find("trial-media").bounds().size.width,
            collapsed_width
        );
        assert_eq!(window.find("trial-toggle-workflow").bounds().top(), top);
    })
    .unwrap();
}

#[gpui_kit::test]
fn audio_workflow_keeps_its_folder_settings_when_the_source_is_also_in_media(
    cx: &mut TestAppContext,
) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            for mode in [Mode::Media, Mode::Audio] {
                this.change_mode(mode, window, cx);
                this.import_seed = this.current().clone();
                this.accept_import(ImportEvent::File {
                    path: "session/take.mp4".into(),
                    root: Some("session".into()),
                    info: MediaInfo {
                        has_audio: true,
                        has_video: true,
                        ..Default::default()
                    },
                });
            }
            assert_eq!(this.rows.len(), 2);
            assert_ne!(this.rows[0].scope, this.rows[1].scope);
            this.select(this.rows[1].id, window, cx);
            assert_eq!(this.current().format, Format::M4a);
            this.change_format(Format::Flac, window, cx);
            this.change_mode(Mode::Media, window, cx);
            assert_eq!(this.filtered_queue().1, vec![0]);
            assert_eq!(this.current().format, Format::Mp4);
            this.clear(window, cx);
            this.change_mode(Mode::Audio, window, cx);
            assert_eq!(this.current().format, Format::Flac);
            assert_eq!(this.filtered_queue().0, 1);
        })
    })
    .unwrap();
}

#[gpui_kit::test]
fn independent_and_folder_settings_survive_selection_and_language(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            cx,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            for (name, root) in [
                ("one.mp4", None),
                ("two.mp4", None),
                ("three.mp4", Some(PathBuf::from("folder"))),
                ("four.mp4", Some(PathBuf::from("folder"))),
            ] {
                this.accept_import(ImportEvent::File {
                    path: name.into(),
                    root,
                    info: MediaInfo {
                        has_video: true,
                        ..Default::default()
                    },
                });
            }
            this.select(2, window, cx);
        });
        window.render_frame(cx);
        window.click("trial.value", cx);
        window.press("ctrl-a", cx);
        window.input("31", cx);
        view.update(cx, |this, cx| {
            this.select(3, window, cx);
            assert_eq!(this.settings[&2].goal, Goal::Quality(31));
            assert_eq!(this.current().goal, Goal::Quality(23));
            this.select(4, window, cx);
        });
        window.render_frame(cx);
        window.click("trial.value", cx);
        window.press("ctrl-a", cx);
        window.input("29", cx);
        window.click("trial-settings", cx);
        window.render_frame(cx);
        view.update(cx, |this, cx| {
            this.english = !this.english;
            cx.notify();
            this.select(5, window, cx);
            assert_eq!(this.current().goal, Goal::Quality(29));
            this.queue_sort = QueueSort::Name;
            this.applied_search = "o".into();
            let (count, rows) = this.filtered_queue();
            assert_eq!(count, 4);
            assert_eq!(rows, vec![3, 0, 1]);
            this.rows[1].state = RowState::Finished(Outcome::Failed("test".into()));
            this.failed_only = true;
            assert_eq!(this.filtered_queue().1, vec![1]);
            assert_eq!(this.selected, Some(5));
            assert_eq!(this.value(VALUE, cx), "29");
            this.select(2, window, cx);
            assert_eq!(this.current().goal, Goal::Quality(31));
            assert!(this.english);
            this.apply_to_all(cx);
            this.select(3, window, cx);
            assert_eq!(this.current().goal, Goal::Quality(31));
            this.select(5, window, cx);
            assert_eq!(this.current().goal, Goal::Quality(29));
        });
    })
    .unwrap();
}
#[gpui_kit::test]
fn invalid_input_blocks_execution_and_terminal_rejects_late_progress(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (handle, view) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.accept_import(ImportEvent::File {
                path: "test.mp4".into(),
                root: None,
                info: MediaInfo {
                    has_video: true,
                    ..Default::default()
                },
            });
            this.select(2, window, cx);
        });
        window.render_frame(cx);
        window.click("trial.value", cx);
        window.press("ctrl-a", cx);
        window.input("invalid", cx);
        window.press("ctrl-enter", cx);
        view.update(cx, |this, cx| {
            assert!(this.editor_error.is_some());
            assert!(this.operation.is_none());
            this.row_runs.insert(2, 1);
            this.apply_event(1, Event::Started(2));
            this.apply_event(1, Event::Finished(2, Outcome::Cancelled));
            this.apply_event(1, Event::Progress(2, 0.9));
            this.apply_event(1, Event::Started(2));
            assert!(matches!(
                this.rows[0].state,
                RowState::Finished(Outcome::Cancelled)
            ));
            assert_eq!(this.rows[0].progress, 0.);
            this.row_runs.insert(2, 2);
            this.rows[0].state = RowState::Ready;
            this.apply_event(1, Event::Started(2));
            this.apply_event(1, Event::Finished(2, Outcome::Failed("old run".into())));
            assert!(matches!(this.rows[0].state, RowState::Ready));
            this.apply_event(2, Event::Started(2));
            this.apply_event(1, Event::Finished(2, Outcome::Cancelled));
            assert!(matches!(this.rows[0].state, RowState::Running));
            cx.notify();
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn submitting_another_file_freezes_its_settings_and_respects_the_worker_limit(
    cx: &mut TestAppContext,
) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            for name in ["first.mp4", "second.mp4"] {
                this.accept_import(ImportEvent::File {
                    path: name.into(),
                    root: None,
                    info: MediaInfo {
                        has_video: true,
                        ..Default::default()
                    },
                });
            }
            let first = Cancellation::default();
            this.run_limit = 1;
            this.run_serial = 1;
            this.running.insert(1, first.clone());
            this.row_runs.insert(2, 1);
            this.apply_event(1, Event::Started(2));
            this.select(3, window, cx);
            this.set_field(VALUE, "29".into(), window, cx);
            this.options.confirm = false;
            this.start(&StartBatch, window, cx);
            this.start(&StartBatch, window, cx);
            assert_eq!(this.running.len(), 1);
            assert_eq!(this.pending.len(), 1);
            assert_eq!(this.pending[0].requests.len(), 1);
            assert_eq!(this.pending[0].requests[0].id, 3);
            this.set_field(VALUE, "35".into(), window, cx);
            this.apply_editor(cx);
            assert_eq!(this.pending[0].requests[0].settings.goal, Goal::Quality(29));
            assert!(matches!(this.rows[1].state, RowState::Queued));
            this.remove(3, window, cx);
            this.edit_name(2, window, cx);
            assert_eq!(this.rows.len(), 2);
            assert!(this.editing_name.is_none());
            this.cancel_workers();
            assert!(first.is_cancelled());
            assert!(this.pending.is_empty());
            assert!(matches!(
                this.rows[1].state,
                RowState::Finished(Outcome::Cancelled)
            ));
            assert!(matches!(this.rows[0].state, RowState::Running));
        })
    })
    .unwrap();
}

#[gpui_kit::test]
fn rename_moves_metadata_through_intermediate_positions(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    let initial = cx
        .update_window(handle, |_, window, app| {
            app.set_reduce_motion(false);
            view.update(app, |this, cx| {
                this.accept_import(ImportEvent::File {
                    path: "rename.mp4".into(),
                    root: None,
                    info: MediaInfo {
                        has_video: true,
                        ..Default::default()
                    },
                });
                cx.notify();
            });
            window.render_frame(app);
            let top = view.read(app).rows[0].geometry.metadata.get().top();
            view.update(app, |this, cx| this.edit_name(2, window, cx));
            window.render_frame(app);
            top
        })
        .unwrap();
    let sample = |cx: &mut TestAppContext, millis| {
        cx.executor().advance_clock(Duration::from_millis(millis));
        cx.update_window(handle, |_, window, app| {
            window.render_frame(app);
            view.read(app).rows[0].geometry.metadata.get().top()
        })
        .unwrap()
    };
    let opening = sample(cx, 60);
    let expanded = sample(cx, 220);
    assert!(
        initial < opening && opening < expanded,
        "{initial:?}, {opening:?}, {expanded:?}"
    );
    cx.update_window(handle, |_, window, app| {
        window.press("escape", app);
        window.render_frame(app);
    })
    .unwrap();
    let closing = sample(cx, 60);
    assert!(
        initial < closing && closing < expanded,
        "{initial:?}, {closing:?}, {expanded:?}, editing {:?}",
        cx.update(|app| view.read(app).editing_name)
    );
    assert_eq!(sample(cx, 220), initial);
}

#[gpui_kit::test]
fn close_waits_for_background_cleanup(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| TrialWorkspace::new(window, cx))
        })
        .unwrap()
    });
    let cancel = Cancellation::default();
    let (release, gate) = std::sync::mpsc::channel();
    let (sender, receiver) = mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        let _ = gate.recv();
        let _ = sender.send(Message::Notice("cleanup complete".into()));
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.operation = Some(cancel.clone());
            this.watch(None, receiver, worker, window, cx);
        })
    })
    .unwrap();
    cx.run_until_parked();
    let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
    assert!(
        !visual.simulate_close(),
        "busy window closed before cleanup"
    );
    assert!(cancel.is_cancelled());
    assert!(cx.windows().contains(&handle));
    release.send(()).unwrap();
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(2));
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        if !cx.windows().contains(&handle) {
            break;
        }
    }
    assert!(
        !cx.windows().contains(&handle),
        "window did not close after cleanup"
    );
}

#[gpui_kit::test]
fn cancelled_import_rejects_queued_files(cx: &mut TestAppContext) {
    let (_, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| TrialWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update(|cx| {
        view.update(cx, |this, _| {
            let cancel = Cancellation::default();
            this.operation = Some(cancel.clone());
            cancel.cancel();
            this.accept_import(ImportEvent::File {
                path: "late.mp4".into(),
                root: None,
                info: MediaInfo {
                    has_video: true,
                    ..Default::default()
                },
            });
            assert!(
                this.rows.is_empty(),
                "queued import arrived after cancellation"
            );
        })
    });
}

fn wait_for_idle(cx: &mut TestAppContext, view: &Entity<TrialWorkspace>) {
    for _ in 0..2000 {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        if cx.update(|cx| !view.read(cx).work_in_flight()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("background operation did not finish");
}

#[gpui_kit::test]
fn cancelled_full_import_channel_drains_before_idle_or_close(cx: &mut TestAppContext) {
    for close in [false, true] {
        let (handle, view) = cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| TrialWorkspace::new(window, cx))
            })
            .unwrap()
        });
        let cancel = Cancellation::default();
        let (sender, receiver) = mpsc::sync_channel(1);
        let file = || {
            Message::Import(ImportEvent::File {
                path: "queued.mp4".into(),
                root: None,
                info: MediaInfo {
                    has_video: true,
                    ..Default::default()
                },
            })
        };
        sender.send(file()).unwrap(); // full before watch begins
        let (release, gate) = mpsc::channel();
        let (drained, drained_notice) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            sender.send(file()).unwrap(); // cannot finish until UI drains after cancel
            drained.send(()).unwrap();
            gate.recv().unwrap(); // cleanup still in progress
        });
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |this, cx| {
                this.operation = Some(cancel.clone());
                this.watch(None, receiver, worker, window, cx);
                if !close {
                    this.cancel(&CancelWork, window, cx);
                }
            })
        })
        .unwrap();
        if close {
            let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
            assert!(!visual.simulate_close());
        }
        assert!(cancel.is_cancelled());
        let mut was_drained = false;
        for _ in 0..200 {
            cx.executor().advance_clock(Duration::from_millis(100));
            cx.run_until_parked();
            if drained_notice.try_recv().is_ok() {
                was_drained = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            was_drained,
            "full sender did not unblock after cancellation"
        );
        cx.update(|cx| {
            let this = view.read(cx);
            assert!(this.rows.is_empty());
            assert_eq!(this.imported, 0);
            assert!(this.operation.is_some(), "idle before worker cleanup");
        });
        assert!(cx.windows().contains(&handle));
        release.send(()).unwrap();
        wait_for_idle(cx, &view);
        cx.update(|cx| assert!(view.read(cx).rows.is_empty()));
        if close {
            assert!(!cx.windows().contains(&handle));
        }
    }
}

#[gpui_kit::test]
fn actual_processing_rescan_and_explicit_result_import(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("原始 image.png");
    fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Assets/intro.png"),
        &input,
    )
    .unwrap();
    let (handle, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| TrialWorkspace::new(window, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.change_mode(Mode::Image, window, cx);
            this.begin_import(vec![input.clone()], window, cx);
        })
    })
    .unwrap();
    wait_for_idle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            assert_eq!(this.rows.len(), 1);
            this.set_field(
                OUTPUT,
                temp.path()
                    .join("custom results")
                    .to_string_lossy()
                    .into_owned(),
                window,
                cx,
            );
            this.options.confirm = false;
            this.start(&StartBatch, window, cx);
        })
    })
    .unwrap();
    wait_for_idle(cx, &view);
    let output = cx.update(|cx| {
        let this = view.read(cx);
        let RowState::Finished(Outcome::Completed { output, .. }) = &this.rows[0].state else {
            panic!(
                "real UI processing failed: {:?}, {}",
                this.rows[0].state,
                this.notice.text(this.english)
            );
        };
        assert!(this.generated.contains(output));
        output.clone()
    });
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            assert_eq!(this.footer_status(), "已结束 1/1");
            this.change_mode(Mode::Media, window, cx);
            assert_eq!(this.footer_status(), "已结束 0/0");
            this.change_mode(Mode::Image, window, cx);
            assert_eq!(this.footer_status(), "已结束 1/1");
        })
    })
    .unwrap();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |this, cx| {
            this.clear(window, cx);
            this.begin_import(vec![temp.path().to_owned()], window, cx);
        })
    })
    .unwrap();
    wait_for_idle(cx, &view);
    cx.update(|cx| {
        let this = view.read(cx);
        assert_eq!(this.rows.len(), 1);
        assert_eq!(
            this.rows[0].input,
            core::canonicalize_clean(&input).unwrap()
        );
        assert!(this.rows[0].folder.is_some());
        assert!(
            this.skipped >= 1,
            "custom generated output was not filtered by UI"
        );
    });
    for _ in 0..2 {
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |this, cx| {
                this.clear(window, cx);
                this.begin_import(vec![output.clone()], window, cx);
            })
        })
        .unwrap();
        wait_for_idle(cx, &view);
        cx.update(|cx| {
            let this = view.read(cx);
            assert_eq!(this.rows.len(), 1);
            assert_eq!(
                this.rows[0].input,
                core::canonicalize_clean(&output).unwrap()
            );
            assert!(this.rows[0].folder.is_none());
        });
    }
}

#[test]
fn deletion_offset_settles_and_reduced_motion_only_fades() {
    let started = std::time::Instant::now();
    let shift = RowShift {
        distance: px(128.),
        started,
    };
    assert_eq!(shift.sample(started, false), (px(128.), 1.));
    assert!(
        (shift.sample(started + Duration::from_millis(80), false).0 - px(64.)).abs() < px(0.01)
    );
    assert_eq!(
        shift.sample(started + Duration::from_millis(160), false),
        (px(0.), 1.)
    );
    assert_eq!(shift.sample(started, true).0, px(0.));
    assert_eq!(
        shift.sample(started + Duration::from_millis(150), true),
        (px(0.), 1.)
    );
}

#[gpui_kit::test]
fn details_modal_keeps_queue_stable_and_closes_cleanly_on_backdrop(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    let original = cx
        .update_window(handle, |_, window, app| {
            view.update(app, |this, cx| {
                for name in ["b.mp4", "c.mp4", "a.mp4"] {
                    this.accept_import(ImportEvent::File {
                        path: name.into(),
                        root: None,
                        info: MediaInfo {
                            has_video: true,
                            ..Default::default()
                        },
                    });
                }
                this.queue_sort = QueueSort::Name;
                cx.notify();
            });
            window.render_frame(app);
            let original = window.find(("remove", 4u64)).bounds();
            view.update(app, |this, cx| this.open_details(4, window, cx));
            original
        })
        .unwrap();
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        // Queue rows stay anchored in place with zero extraction jump while details modal is open.
        assert_eq!(window.find(("remove", 4u64)).bounds(), original);
        assert!(view.read(app).details.is_some());
        // Click backdrop area to trigger smooth centered close transition.
        window.click("trial-media", app);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        assert!(view.read(app).details.is_none());
        assert_eq!(window.find(("remove", 4u64)).bounds(), original);
        assert!(window.find(("remove", 2u64)).bounds().top() > original.top());
    })
    .unwrap();
}

#[gpui_kit::test]
fn diagnostics_locates_invalid_hidden_output_field(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            // Set an invalid relative output path while output options section is collapsed.
            assert!(!this.is_section_expanded("sec-output-settings"));
            this.set_field(OUTPUT, "relative-folder".into(), window, cx);
            this.apply_editor(cx);
            assert!(this.editor_error.is_some());
            assert!(this.is_field_invalid(OUTPUT));
            let entries = this.invalid_field_entries();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].0, OUTPUT);
            // Open diagnostics sheet and trigger locate action.
            this.show_diagnostics_sheet(window, cx);
            assert!(this.sheet.is_some());
            this.locate_invalid_field(OUTPUT, window, cx);
            assert!(this.is_section_expanded("sec-output-settings"));
        });
        window.render_frame(app);
    })
    .unwrap();
}

#[gpui_kit::test]
fn details_can_reverse_from_a_missing_thumbnail_and_close_after_source_scrolls_out(
    cx: &mut TestAppContext,
) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        app.set_reduce_motion(true);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        app.set_reduce_motion(true);
        view.update(app, |this, cx| {
            this.english = true;
            for index in 0..10 {
                this.accept_import(ImportEvent::File {
                    path: format!("very long file name for the detail title {index}.mp4").into(),
                    root: None,
                    info: MediaInfo {
                        has_video: true,
                        ..Default::default()
                    },
                });
            }
            cx.notify();
        });
        window.render_frame(app);
        view.update(app, |this, cx| {
            assert!(this.detail_row_visible(2, window));
            this.open_details(2, window, cx);
            assert!(this.details.is_some());
        });
        window.render_frame(app);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            this.queue_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(gpui_kit::point(px(0.), px(-600.)));
            assert!(!this.detail_row_visible(2, window));
            this.close_details(window, cx);
        });
        window.render_frame(app);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(160));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        view.update(app, |this, _| {
            assert!(this.details.is_none());
            assert!(this.focus.is_focused(window));
            assert_eq!(this.rows.len(), 10);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn studio_appearance_switches_themes_and_ignores_legacy_glass_option(cx: &mut TestAppContext) {
    let legacy: crate::task_options::DesktopOptions =
        serde_json::from_str(r#"{"confirm":false,"scale":110,"enhanced_glass":true}"#)
            .expect("legacy desktop.json with enhanced_glass should still deserialize cleanly");
    assert!(!legacy.confirm);
    assert_eq!(legacy.scale, 110);

    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        window.click("trial-settings", app);
        window.render_frame(app);
        window.click("trial-theme-dark", app);
        window.render_frame(app);
        assert_eq!(view.read(app).theme_override, Some(ThemeMode::Dark));
        window.click("trial-theme-light", app);
        window.render_frame(app);
        assert_eq!(view.read(app).theme_override, Some(ThemeMode::Light));
        window.click("trial-theme-system", app);
        window.render_frame(app);
        assert_eq!(view.read(app).theme_override, None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn custom_preset_manager_saves_renames_updates_and_deletes(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        view.update(app, |this, cx| {
            this.custom_presets.clear();
            this.current_mut().goal = Goal::Quality(19);
            this.load_editor(window, cx);
            this.open_preset_manager(window, cx);
            assert!(this.sheet.is_some());
            this.preset_name_input.update(cx, |input, cx| {
                input.set_value("   ", window, cx);
            });
            this.submit_preset_form(window, cx);
            assert!(
                this.preset_error.is_some(),
                "Blank preset name should be rejected"
            );
            assert!(this.custom_presets.is_empty());

            this.preset_name_input.update(cx, |input, cx| {
                input.set_value("My Cinema 4K", window, cx);
            });
            this.preset_note_input.update(cx, |input, cx| {
                input.set_value("High bitrate archival", window, cx);
            });
            this.submit_preset_form(window, cx);
            assert!(this.preset_error.is_none());
            assert_eq!(this.custom_presets.len(), 1);
            assert_eq!(this.custom_presets[0].name_zh, "My Cinema 4K");
            assert_eq!(this.custom_presets[0].settings.goal, Goal::Quality(19));

            // Duplicate name rejection
            this.preset_name_input.update(cx, |input, cx| {
                input.set_value("my cinema 4k", window, cx);
            });
            this.submit_preset_form(window, cx);
            assert!(
                this.preset_error.is_some(),
                "Duplicate custom preset name should be rejected"
            );
            assert_eq!(this.custom_presets.len(), 1);

            // Rename existing preset
            let id = this.custom_presets[0].id.clone();
            this.begin_rename_preset(id.clone(), window, cx);
            assert_eq!(this.editing_preset_id.as_deref(), Some(id.as_str()));
            this.preset_name_input.update(cx, |input, cx| {
                input.set_value("Studio Master", window, cx);
            });
            this.submit_preset_form(window, cx);
            assert!(this.preset_error.is_none());
            assert!(this.editing_preset_id.is_none());
            assert_eq!(this.custom_presets[0].id, id);
            assert_eq!(this.custom_presets[0].name_zh, "Studio Master");

            // Update preset with new settings
            this.current_mut().goal = Goal::Quality(24);
            this.load_editor(window, cx);
            this.update_custom_preset_settings(&id, cx);
            assert_eq!(this.custom_presets[0].settings.goal, Goal::Quality(24));

            // Delete preset
            this.delete_custom_preset(&id, cx);
            assert!(this.custom_presets.is_empty());
        });
        window.render_frame(app);
    })
    .unwrap();
}

#[gpui_kit::test]
fn preview_stage_defaults_expanded_and_supports_controls_and_theater(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            assert!(
                this.preview.expanded,
                "Preview stage should default to expanded"
            );
            this.accept_import(ImportEvent::File {
                path: "sample-preview.mp4".into(),
                root: None,
                info: MediaInfo {
                    has_video: true,
                    width: 1920,
                    height: 1080,
                    duration: 12.0,
                    ..Default::default()
                },
            });
            this.selected = this.rows.first().map(|r| r.id);
            this.load_editor(window, cx);
            cx.notify();
        });
        window.render_frame(app);
        // Split comparison toggle & collapse/expand controls exist and work
        window.click("trial-preview-split", app);
        window.render_frame(app);
        assert_eq!(view.read(app).preview.split_override, Some(true));

        window.click("trial-preview-collapse", app);
        window.render_frame(app);
        assert!(!view.read(app).preview.expanded);

        window.click("trial-preview-expand", app);
        window.render_frame(app);
        assert!(view.read(app).preview.expanded);

        // Set In / Set Out trim buttons sync directly to active settings
        view.update(app, |this, cx| {
            this.preview.timestamp = 2.5;
            cx.notify();
        });
        window.render_frame(app);
        window.click("trial-preview-set-in", app);
        window.render_frame(app);
        assert!((view.read(app).current().trim_start - 2.5).abs() < 0.01);

        // Enlarge opens Theater preview modal
        window.click("trial-preview-theater", app);
        window.render_frame(app);
        assert!(
            view.read(app)
                .sheet
                .as_ref()
                .is_some_and(|s| s.is_preview_theater())
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn mcp_status_pill_opens_sheet_and_navigates_to_ai_settings(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        // Clicking the bottom-right MCP status pill (left of GPU status) opens MCP status sheet.
        window.click("trial-mcp-status", app);
        window.render_frame(app);
        assert!(
            view.read(app).sheet.as_ref().is_some_and(|s| s.is_mcp()),
            "Expected MCP status sheet to open after clicking trial-mcp-status"
        );
        // Clicking "Open AI / MCP Settings" transitions directly into Settings sheet.
        window.click("mcp-sheet-open-settings", app);
        window.render_frame(app);
        assert!(
            view.read(app)
                .sheet
                .as_ref()
                .is_some_and(|s| s.is_settings()),
            "Expected Settings sheet to open from MCP status sheet"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn field_level_errors_pdf_mode_fft_console_and_collapsible_sections(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(820.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        view.update(app, |this, cx| {
            // 1. Progressive disclosure: advanced sections start collapsed.
            assert!(!this.is_section_expanded("sec-media-codec"));
            assert!(!this.is_section_expanded("sec-media-trim"));

            // 2. Field-level validation marks exact invalid input and clears on fix.
            this.set_field(VALUE, "99".into(), window, cx);
            this.apply_editor(cx);
            assert!(this.editor_error.is_some());
            assert!(this.is_field_invalid(VALUE));
            assert!(!this.is_field_invalid(OUTPUT));

            this.set_field(VALUE, "23".into(), window, cx);
            this.apply_editor(cx);
            assert!(this.editor_error.is_none());
            assert!(!this.is_field_invalid(VALUE));

            // 3. Switch to PDF mode, render preview command using `ffc pdf` (never `ffmpeg`).
            this.change_mode(Mode::Pdf, window, cx);
            assert_eq!(this.mode, Mode::Pdf);
            assert_eq!(this.current().format, Format::Pdf);
            this.rows.push(Row {
                mode: Mode::Pdf,
                geometry: Default::default(),
                id: 9001,
                input: PathBuf::from("C:/docs/sample.pdf"),
                thumbnail: None,
                info: MediaInfo {
                    is_pdf: true,
                    pdf_pages: 5,
                    pdf_version: "1.7".into(),
                    bytes: 4096,
                    ..MediaInfo::default()
                },
                scope: 9001,
                folder: None,
                included: true,
                state: RowState::Ready,
                progress: 0.,
            });
            this.settings.insert(9001, Settings::new(Mode::Pdf));
            this.selected = Some(9001);
            this.load_editor(window, cx);
            let cmd = this.preview(cx);
            assert!(cmd.starts_with("ffc pdf compress"), "got: {cmd}");
            assert!(
                !cmd.contains("ffmpeg"),
                "must not emit ffmpeg syntax: {cmd}"
            );

            // 4. Console built-in commands work without blocking.
            this.run_terminal_command("help".into(), window, cx);
            assert!(this.terminal_lines.len() > 2);
            this.run_terminal_command("status".into(), window, cx);
            assert!(
                this.terminal_lines
                    .back()
                    .is_some_and(|l| l.text.contains("Mode: Pdf"))
            );
            this.run_terminal_command("clear".into(), window, cx);
            assert!(this.terminal_lines.is_empty());
        });
        window.render_frame(app);
    })
    .unwrap();
}

#[gpui_kit::test]
fn ai_assistant_entry_opens_dialog_and_summary_lives_in_input_area(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(780.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        // Bottom-left AI/MCP icon is reachable even when the workflow rail starts collapsed.
        let ai_bounds = window.find("trial-ai-assistant").bounds();
        assert!(ai_bounds.left() < px(80.));
        // Input summary button now resides inside the input files column (to the right of the rail).
        let summary_bounds = window.find("trial-workflow-summary").bounds();
        assert!(summary_bounds.left() > ai_bounds.right());

        // Clicking bottom-left AI/MCP icon opens the built-in FFCraft AI three-pane studio.
        window.click("trial-ai-assistant", app);
        window.render_frame(app);
        assert!(
            view.read(app)
                .sheet
                .as_ref()
                .is_some_and(|s| s.is_ai_assistant()),
            "Expected FFCraft AI dialog to open"
        );
        let close_bounds = window.find("workspace-sheet-close").bounds();
        let send_bounds = window.find("ai-send-btn").bounds();
        let new_chat_bounds = window.find("ai-new-session-btn").bounds();
        let mcp_tab_bounds = window.find("ai-inspector-tab-mcp").bounds();
        assert!(
            close_bounds.right() > px(1080.) && close_bounds.top() < px(140.),
            "Expected FFCraft AI close button near top-right of modal, got {:?}",
            close_bounds
        );
        assert!(
            send_bounds.bottom() > px(600.),
            "Expected FFCraft AI composer near bottom of modal, got {:?}",
            send_bounds
        );
        // Three-pane layout: left sidebar < center composer < right inspector.
        assert!(new_chat_bounds.right() < send_bounds.left());
        assert!(mcp_tab_bounds.left() > send_bounds.left());

        // Agent selector is collapsed into a dropdown instead of a flat chip list.
        window.click("ai-agent-dropdown", app);
        window.render_frame(app);
        assert!(view.read(app).ai_assistant.agent_menu_open);
        // Opening the dropdown exposes the inline Rescan action inside the floating menu.
        assert!(window.find("ai-rescan-agents").bounds().size.width > px(40.));

        // Clicking dropdown again closes it cleanly.
        window.click("ai-agent-dropdown", app);
        window.render_frame(app);
        assert!(!view.read(app).ai_assistant.agent_menu_open);

        // `@` trigger opens the path/queue picker and `/` trigger opens slash workflow shortcuts.
        window.click("ai-insert-at-trigger", app);
        window.render_frame(app);
        assert!(
            view.read(app).ai_assistant.picker_open,
            "Expected @ path picker to open"
        );
        assert!(!view.read(app).ai_assistant.picker_items.is_empty());

        view.update(app, |this, cx| {
            this.ai_assistant
                .prompt_input
                .update(cx, |i, cx| i.set_value("/com".to_owned(), window, cx));
            this.update_ai_path_picker(cx);
        });
        window.render_frame(app);
        assert!(view.read(app).ai_assistant.picker_open);
        assert!(
            view.read(app)
                .ai_assistant
                .picker_items
                .iter()
                .any(|item| item.label == "/compress")
        );
        view.update(app, |this, cx| {
            this.accept_ai_path_suggestion(0, window, cx);
        });
        window.render_frame(app);
        assert!(!view.read(app).ai_assistant.picker_open);

        // Dropping files while AI Studio is open attaches them directly to AI session context.
        let fake_drop = PathBuf::from("dropped_demo.mp4");
        view.update(app, |this, cx| {
            this.attach_ai_files(std::slice::from_ref(&fake_drop), cx);
        });
        window.render_frame(app);
        assert_eq!(view.read(app).ai_assistant.attached_files, vec![fake_drop]);

        // External MCP client flow remains reachable directly from the AI dialog.
        window.click("ai-open-external-mcp", app);
        window.render_frame(app);
        assert!(
            view.read(app).sheet.as_ref().is_some_and(|s| s.is_mcp()),
            "Expected External MCP status sheet to open from AI Assistant dialog"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn ai_picker_is_keyboard_driven_with_arrows_and_tab_completion(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(780.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        window.click("trial-ai-assistant", app);
        window.render_frame(app);
        view.update(app, |this, cx| {
            this.ai_assistant
                .prompt_input
                .update(cx, |i, cx| i.set_value("/".to_owned(), window, cx));
            this.ai_assistant
                .prompt_input
                .read(cx)
                .focus_handle(cx)
                .focus(window, cx);
            this.update_ai_path_picker(cx);
        });
        window.render_frame(app);
        assert!(view.read(app).ai_picker_has_items());
        assert_eq!(view.read(app).ai_assistant.picker_cursor, 0);

        let key = |k: &str| gpui_kit::Keystroke::parse(k).unwrap();
        // ↓ ↓ ↑ moves the highlight instead of the single-line editor swallowing the arrows.
        window.dispatch_keystroke(key("down"), app);
        window.dispatch_keystroke(key("down"), app);
        window.dispatch_keystroke(key("up"), app);
        window.render_frame(app);
        assert_eq!(view.read(app).ai_assistant.picker_cursor, 1);
        let expected = view.read(app).ai_assistant.picker_items[1]
            .insert_text
            .clone();

        // Tab completes the highlighted entry and dismisses the menu.
        window.dispatch_keystroke(key("tab"), app);
        window.render_frame(app);
        assert!(!view.read(app).ai_assistant.picker_open);
        assert_eq!(
            view.read(app)
                .ai_assistant
                .prompt_input
                .read(app)
                .value()
                .to_string(),
            expected
        );

        // Esc closes a re-opened menu without dismissing the assistant dialog.
        view.update(app, |this, cx| {
            this.ai_assistant
                .prompt_input
                .update(cx, |i, cx| i.set_value("@".to_owned(), window, cx));
            this.update_ai_path_picker(cx);
        });
        window.render_frame(app);
        assert!(view.read(app).ai_picker_has_items());
        window.dispatch_keystroke(key("escape"), app);
        window.render_frame(app);
        assert!(!view.read(app).ai_assistant.picker_open);
        assert!(
            view.read(app)
                .sheet
                .as_ref()
                .is_some_and(|s| s.is_ai_assistant())
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn ffcraft_ai_enter_executes_without_closing_and_supports_sessions_trace_and_mcp_logs(
    cx: &mut TestAppContext,
) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(780.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    // 1. Shift+Enter inserts a newline without submitting; plain Enter executes the prompt
    //    and NEVER closes or hides the FFCraft AI window.
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        window.click("trial-ai-assistant", app);
        window.render_frame(app);

        let key = |k: &str| gpui_kit::Keystroke::parse(k).unwrap();
        view.update(app, |this, cx| {
            // Keep test deterministic & offline: avoid spawning any external CLI agent on host.
            this.ai_assistant.store = AiChatStore::default();
            this.ai_assistant.probe_task = None;
            this.ai_assistant.probing = false;
            this.ai_assistant.selected_agent = core::AiAgentKind::Builtin;
            this.ai_assistant.agents = vec![core::DetectedAiAgent {
                kind: core::AiAgentKind::Builtin,
                executable: None,
                status: core::AiAgentStatus::BuiltinReady,
                mcp_auto_attach: false,
                detail_zh: String::new(),
                detail_en: String::new(),
            }];
            this.ai_assistant.prompt_input.update(cx, |i, cx| {
                i.set_value("检查视频信息".to_owned(), window, cx)
            });
            this.ai_assistant
                .prompt_input
                .read(cx)
                .focus_handle(cx)
                .focus(window, cx);
        });
        window.render_frame(app);
        window.dispatch_keystroke(key("shift-enter"), app);
        window.render_frame(app);
    })
    .unwrap();
    cx.update_window(handle, |_, window, app| {
        assert!(
            view.read(app)
                .ai_assistant
                .store
                .active_session()
                .messages
                .is_empty(),
            "Shift+Enter must insert a newline without submitting"
        );
        assert!(
            view.read(app)
                .ai_assistant
                .prompt_input
                .read(app)
                .value()
                .contains('\n'),
            "Shift+Enter must insert a newline into the multi-line composer"
        );
        let key = |k: &str| gpui_kit::Keystroke::parse(k).unwrap();
        window.dispatch_keystroke(key("enter"), app);
        window.render_frame(app);
    })
    .unwrap();
    let agent_msg_id = cx
        .update_window(handle, |_, window, app| {
            window.render_frame(app);
            assert!(
                view.read(app)
                    .sheet
                    .as_ref()
                    .is_some_and(|s| s.is_ai_assistant()),
                "Pressing Enter must NOT close or hide the FFCraft AI window"
            );
            assert!(
                !view
                    .read(app)
                    .ai_assistant
                    .store
                    .active_session()
                    .messages
                    .is_empty(),
                "Pressing Enter must submit the prompt into the active conversation"
            );
            // Stop any background run so we can exercise multi-session & trace UI deterministically.
            view.update(app, |this, cx| {
                this.cancel_ai_task(cx);
                this.ai_assistant.running = false;
                this.ai_assistant.active_run_session_id = None;
                this.ai_assistant.run_task = None;
                cx.notify();
            });
            window.render_frame(app);

            // 2. Multi-session creation & switching in left history sidebar.
            let first_session_id = view.read(app).ai_assistant.store.active_session_id;
            window.click("ai-new-session-btn", app);
            window.render_frame(app);
            let second_session_id = view.read(app).ai_assistant.store.active_session_id;
            assert_ne!(first_session_id, second_session_id);
            assert_eq!(view.read(app).ai_assistant.store.sessions.len(), 2);

            // Switch back to the first historical session by clicking its sidebar row.
            window.click(("ai-session-row", first_session_id), app);
            window.render_frame(app);
            assert_eq!(
                view.read(app).ai_assistant.store.active_session_id,
                first_session_id
            );

            // 3. Detailed analysis process starts collapsed and can be expanded/collapsed by user,
            //    and clicking "View MCP Logs ->" switches the right panel straight to MCP Logs.
            let agent_msg_id = view.update(app, |this, cx| {
                let sid = this.ai_assistant.store.active_session_id;
                let id = this.ai_assistant.store.push_message(
                    sid,
                    AiChatMessage {
                        id: 0,
                        timestamp_unix_ms: crate::ai_history::now_unix_ms(),
                        role: AiChatRole::Agent,
                        author: "Codex".into(),
                        text: "已完成媒体分析。".into(),
                        ok: true,
                        trace: Some(AiTaskTrace {
                            agent_id: "codex".into(),
                            agent_name: "Codex".into(),
                            duration_ms: 2400,
                            input_files: Vec::new(),
                            output_files: Vec::new(),
                            output_file_sizes: Vec::new(),
                            mcp_tools: vec!["media_probe".into()],
                            summary: "Codex 已完成媒体处理".into(),
                            process_lines: vec!["$ ffc probe demo.mp4".into()],
                            mcp_events: vec![AiMcpEventSnapshot {
                                timestamp_unix_ms: crate::ai_history::now_unix_ms(),
                                client: "Codex".into(),
                                tool: "media_probe".into(),
                                ok: true,
                                duration_ms: 42,
                                summary: "media_probe ok (42 ms)".into(),
                                output_preview: "{\"duration\":12.5}".into(),
                            }],
                        }),
                        attachments: Vec::new(),
                    },
                );
                this.mcp_events.push(core::McpEventRecord {
                    timestamp_unix_ms: crate::ai_history::now_unix_ms(),
                    client: "Codex".into(),
                    tool: "media_probe".into(),
                    ok: true,
                    duration_ms: 42,
                    summary: "media_probe ok (42 ms)".into(),
                    output_preview: "{\"duration\":12.5}".into(),
                });
                cx.notify();
                id
            });
            window.render_frame(app);
            // Collapsed by default
            assert!(
                !view
                    .read(app)
                    .ai_assistant
                    .expanded_traces
                    .contains(&agent_msg_id)
            );
            window.click(("ai-trace-toggle", agent_msg_id), app);
            window.render_frame(app);
            assert!(
                view.read(app)
                    .ai_assistant
                    .expanded_traces
                    .contains(&agent_msg_id)
            );
            agent_msg_id
        })
        .unwrap();
    // Advance clock past `motion::EXPAND` (240ms) so the animated trace accordion settles open.
    cx.executor().advance_clock(Duration::from_millis(260));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);

        // Jump to MCP logs from inside the expanded analysis trace
        window.click(("ai-trace-mcp", agent_msg_id), app);
        window.render_frame(app);
        assert!(view.read(app).ai_assistant.inspector_open);
        assert_eq!(
            view.read(app).ai_assistant.inspector_tab,
            AiInspectorTab::McpLog
        );
        // Verify MCP event card is actually rendered in the right MCP Logs panel
        assert!(window.find(("ai-mcp-ev-card", 0usize)).bounds().size.height > px(20.));

        // Collapsing left sidebar animates continuously instead of snapping in a single frame.
        window.click("ai-sidebar-toggle", app);
        window.render_frame(app);
        assert!(!view.read(app).ai_assistant.sidebar_open);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(90));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        // Mid-flight: header expand button is already emerging smoothly
        assert!(window.find("ai-sidebar-expand").bounds().size.width > px(4.));
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(160));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        assert!(window.find("ai-sidebar-expand").bounds().size.width >= px(24.));

        // Close sheet cleanly before teardown so animation/blink timers stop immediately.
        view.update(app, |this, cx| {
            this.sheet = None;
            this.ai_assistant.probe_task = None;
            this.ai_assistant.run_task = None;
            cx.notify();
        });
        window.blur(app);
        window.render_frame(app);
    })
    .unwrap();
}

#[gpui_kit::test]
fn details_return_triggers_landing_echo_with_zero_queue_shift(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(760.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    let card_bounds = cx
        .update_window(handle, |_, window, app| {
            view.update(app, |this, cx| {
                this.accept_import(ImportEvent::File {
                    path: "clip.mp4".into(),
                    root: None,
                    info: MediaInfo {
                        has_video: true,
                        ..Default::default()
                    },
                });
                cx.notify();
            });
            window.render_frame(app);
            let b = window.find(("remove", 2u64)).bounds();
            view.update(app, |this, cx| this.open_details(2, window, cx));
            b
        })
        .unwrap();
    cx.executor().advance_clock(Duration::from_millis(280));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        assert_eq!(window.find(("remove", 2u64)).bounds(), card_bounds);
        view.update(app, |this, cx| this.close_details(window, cx));
        window.render_frame(app);
    })
    .unwrap();
    cx.executor().advance_clock(Duration::from_millis(250));
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        assert!(view.read(app).details.is_none());
        assert_eq!(
            view.read(app).details_landing_echo.map(|(id, _)| id),
            Some(2u64)
        );
        assert_eq!(window.find(("remove", 2u64)).bounds(), card_bounds);
    })
    .unwrap();
}

#[gpui_kit::test]
fn image_mode_pro_param_diffs_and_single_reset_work(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            this.change_mode(Mode::Image, window, cx);
            this.current_mut().format = Format::Webp;
            this.current_mut().webp_lossless = true;
            this.current_mut().image_bg_color = "#112233".into();
            this.current_mut().texture.flip_normal_y = true;
            let keys: Vec<&str> = this
                .modified_params(this.current())
                .into_iter()
                .map(|m| m.key)
                .collect();
            assert!(keys.contains(&"webp_lossless"));
            assert!(keys.contains(&"image_bg_color"));
            assert!(keys.contains(&"texture_ops"));

            this.reset_single_param("webp_lossless", window, cx);
            this.reset_single_param("image_bg_color", window, cx);
            this.reset_single_param("texture_ops", window, cx);
            let keys_after: Vec<&str> = this
                .modified_params(this.current())
                .into_iter()
                .map(|m| m.key)
                .collect();
            assert!(!keys_after.contains(&"webp_lossless"));
            assert!(!keys_after.contains(&"image_bg_color"));
            assert!(!keys_after.contains(&"texture_ops"));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn hybrid_custom_numeric_inputs_and_param_search_work(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            // Custom non-preset values in Media mode
            this.set_field(SPEED, "1.15".into(), window, cx);
            this.set_field(AUDIO_FADE_IN, "0.75".into(), window, cx);
            this.set_field(AUDIO_FADE_OUT, "2.25".into(), window, cx);
            this.set_field(AUDIO_HIGHPASS, "120".into(), window, cx);
            this.set_field(AUDIO_DELAY_MS, "-180".into(), window, cx);
            this.set_field(AUDIO_SILENCE_DB, "-32".into(), window, cx);
            this.set_field(VIDEO_FADE_IN, "1.2".into(), window, cx);
            this.set_field(VIDEO_FADE_OUT, "0.8".into(), window, cx);
            this.set_field(LUT_INTENSITY, "65".into(), window, cx);
            this.set_field(TEXT_WM_TEXT, "CONFIDENTIAL".into(), window, cx);
            this.set_field(TEXT_WM_FONT_SIZE, "42".into(), window, cx);
            this.set_field(WM_MARGIN, "28".into(), window, cx);
            this.set_field(SUB_FONT_SIZE, "26".into(), window, cx);
            this.set_field(SUB_MARGIN_V, "32".into(), window, cx);
            this.apply_editor(cx);
            assert!(this.editor_error.is_none(), "{:?}", this.editor_error);

            let s = this.current();
            assert!((s.speed - 1.15).abs() < 1e-6);
            assert!((s.audio_fade_in - 0.75).abs() < 1e-6);
            assert!((s.audio_fade_out - 2.25).abs() < 1e-6);
            assert_eq!(s.audio_highpass_hz, 120);
            assert_eq!(s.audio_delay_ms, -180);
            assert!((s.audio_silence_threshold_db - (-32.0)).abs() < 1e-4);
            assert!((s.video_fade_in - 1.2).abs() < 1e-6);
            assert!((s.video_fade_out - 0.8).abs() < 1e-6);
            assert!((s.lut_intensity - 0.65).abs() < 1e-4);
            assert_eq!(s.text_watermark, "CONFIDENTIAL");
            assert_eq!(s.text_watermark_font_size, 42);
            assert_eq!(s.watermark_margin_px, 28);
            assert_eq!(s.subtitle_font_size, 26);
            assert_eq!(s.subtitle_margin_v, 32);

            // Param search finds and jumps cleanly
            let hits = this.param_search_matches("淡入");
            assert!(!hits.is_empty());
            let first = hits[0];
            this.jump_to_param_search_entry(first, window, cx);
            assert_eq!(this.param_tab, first.tab);

            // Custom Icon sizes & Alpha dilation in Image mode
            this.change_mode(Mode::Image, window, cx);
            this.change_format(Format::Ico, window, cx);
            this.set_field(ICON_RADIUS, "18".into(), window, cx);
            this.set_field(ICON_PADDING, "9".into(), window, cx);
            this.set_field(ICON_SIZES, "16, 32, 48, 128, 256".into(), window, cx);
            this.set_field(ALPHA_DILATE, "1".into(), window, cx);
            this.apply_editor(cx);
            assert!(this.editor_error.is_none(), "{:?}", this.editor_error);
            let img_s = this.current();
            assert_eq!(img_s.icon.corner_radius_percent, 18);
            assert_eq!(img_s.icon.padding_percent, 9);
            assert_eq!(img_s.icon.sizes, vec![16, 32, 48, 128, 256]);
            assert_eq!(img_s.texture.alpha_dilation_px, 1);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn queue_multi_select_batch_ops_and_pdf_reorder_work(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            this.change_mode(Mode::Pdf, window, cx);
            for name in ["a.pdf", "b.pdf", "c.pdf"] {
                this.accept_import(ImportEvent::File {
                    path: name.into(),
                    root: None,
                    info: MediaInfo {
                        is_pdf: true,
                        pdf_pages: 2,
                        ..Default::default()
                    },
                });
            }
            let ids: Vec<u64> = this.rows.iter().map(|r| r.id).collect();
            assert_eq!(ids.len(), 3);

            // Reorder c.pdf before a.pdf (changes actual execution order for PDF Merge!)
            this.reorder_row(ids[2], ids[0], cx);
            let after_drag: Vec<u64> = this.rows.iter().map(|r| r.id).collect();
            assert_eq!(after_drag, vec![ids[2], ids[0], ids[1]]);

            // Move c.pdf down by 1 -> [a, c, b]
            this.move_row_by(ids[2], 1, cx);
            let after_step: Vec<u64> = this.rows.iter().map(|r| r.id).collect();
            assert_eq!(after_step, vec![ids[0], ids[2], ids[1]]);

            // Shift+Click range selection across first 2 items + batch delete
            let plain = gpui_kit::Modifiers::default();
            let shift = gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            };
            this.handle_row_click(after_step[0], plain, window, cx);
            this.handle_row_click(after_step[1], shift, window, cx);
            assert_eq!(this.multi_selected_ids_in_mode().len(), 2);

            this.remove_multi_selected(window, cx);
            assert_eq!(this.rows.len(), 1);
            assert_eq!(this.rows[0].id, after_step[2]);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn ai_groups_and_settings_sync_work_in_workspace(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            let sid = this.ai_assistant.store.active_session_id;
            this.create_ai_group(window, cx);
            let gid = this.ai_assistant.store.groups[0].id;
            this.move_ai_session_to_group(sid, Some(gid), cx);
            assert_eq!(this.ai_assistant.store.active_session().group_id, Some(gid));

            // Deleting group preserves session cleanly in Ungrouped
            this.delete_ai_group(gid, cx);
            assert!(this.ai_assistant.store.groups.is_empty());
            assert_eq!(this.ai_assistant.store.active_session().group_id, None);

            // Syncing AI recommended settings populates Inspector without executing
            let base = this.current().clone();
            let rec = crate::ai_history::extract_recommended_settings(
                "建议 H.265 CRF 21 1080p 60fps",
                None,
                this.mode,
                &base,
            )
            .expect("should parse recommendations");
            this.sync_ai_recommended_settings(99, rec, window, cx);
            assert_eq!(this.current().codec, core::VideoCodec::H265);
            assert_eq!(this.current().goal, Goal::Quality(21));
            assert_eq!(this.current().max_height, 1080);
            assert_eq!(this.current().fps, 60);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn trim_handle_drag_does_not_move_playhead_timestamp(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            this.preview.duration = 20.0;
            this.preview.timestamp = 6.0;
            this.preview.timeline_bounds[0].set(gpui_kit::Bounds::new(
                gpui_kit::point(gpui_kit::px(100.), gpui_kit::px(0.)),
                gpui_kit::size(gpui_kit::px(200.), gpui_kit::px(36.)),
            ));

            // Dragging TrimStart to 25% (x = 150 -> 5.0s) must keep playhead at 6.0s.
            this.update_timeline_from_pointer(
                gpui_kit::px(150.),
                super::preview::ScrubTarget::TrimStart,
                window,
                cx,
            );
            assert!((this.current().trim_start - 5.0).abs() < 0.05);
            assert!((this.preview.timestamp - 6.0).abs() < 0.01);

            // Dragging TrimEnd to 75% (x = 250 -> 15.0s) must keep playhead at 6.0s.
            this.update_timeline_from_pointer(
                gpui_kit::px(250.),
                super::preview::ScrubTarget::TrimEnd,
                window,
                cx,
            );
            assert!((this.current().trim_end.unwrap_or(0.0) - 15.0).abs() < 0.05);
            assert!((this.preview.timestamp - 6.0).abs() < 0.01);

            // Dragging Playhead explicitly to 50% (x = 200 -> 10.0s) lands with 0.0px offset.
            this.update_timeline_from_pointer(
                gpui_kit::px(200.),
                super::preview::ScrubTarget::Playhead,
                window,
                cx,
            );
            assert!((this.preview.timestamp - 10.0).abs() < 0.05);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn settings_and_info_sheets_render_selectable_text_cleanly(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            this.open_mcp_settings(window, cx);
            assert!(this.sheet.as_ref().is_some_and(|s| s.is_settings()));
        });
        let _ = window.draw(app);
        view.update(app, |this, cx| {
            this.show_hardware_sheet(window, cx);
        });
        let _ = window.draw(app);
        view.update(app, |this, cx| {
            this.show_diagnostics_sheet(window, cx);
        });
        let _ = window.draw(app);
        view.update(app, |this, cx| {
            this.dismiss_sheet(cx);
        });
        let _ = window.draw(app);
    })
    .unwrap();
}

#[gpui_kit::test]
fn selectable_text_mouse_drag_selects_in_settings_dialog_and_main_workspace(
    cx: &mut TestAppContext,
) {
    let (handle, _view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });

    // 1. Open Settings -> Appearance tab (rendered inside Dialog / deferred layer)
    cx.update_window(handle, |_, window, app| {
        window.render_frame(app);
        window.click("trial-settings", app);
        window.render_frame(app);
        let hint_bounds = super::view::test_selectable_bounds("settings-font-label-hint")
            .expect("settings-font-label-hint should be painted inside General Settings");

        let drag_y = hint_bounds.top() + px(8.);
        let start_pt = gpui_kit::point(hint_bounds.left() + px(2.), drag_y);
        let end_pt = gpui_kit::point(hint_bounds.right() - px(2.), drag_y);

        window.drag(start_pt, end_pt, app);
        window.render_frame(app);
        let selected = gpui_kit::base::TextSelection::selected_text(window, app);
        assert!(
            !selected.trim().is_empty(),
            "expected mouse drag on Settings text to select text, got empty (hint_bounds={hint_bounds:?})"
        );
        // Second frame must retain selection (proving deferred Dialog does not sweep/clear it)
        window.render_frame(app);
        let retained = gpui_kit::base::TextSelection::selected_text(window, app);
        assert_eq!(
            retained, selected,
            "selection inside Settings Dialog must persist across frames"
        );

        // 2. Dismiss Settings and verify drag selection inside the main workspace too.
        window.click("workspace-sheet-close", app);
        super::view::test_clear_selectable_bounds();
        window.render_frame(app);
        let (ws_id, ws_bounds) = super::view::test_any_selectable_bounds()
            .expect("main workspace should paint at least one selectable_text hint");
        let ws_y = ws_bounds.top() + px(8.);
        window.drag(
            gpui_kit::point(ws_bounds.left() + px(2.), ws_y),
            gpui_kit::point(ws_bounds.right() - px(2.), ws_y),
            app,
        );
        window.render_frame(app);
        let ws_selected = gpui_kit::base::TextSelection::selected_text(window, app);
        assert!(
            !ws_selected.trim().is_empty(),
            "expected mouse drag on main workspace hint `{ws_id}` to select text (bounds={ws_bounds:?})"
        );
        window.render_frame(app);
        assert_eq!(
            gpui_kit::base::TextSelection::selected_text(window, app),
            ws_selected,
            "main workspace selection must persist across frames"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn dropping_cross_type_files_auto_switches_mode_and_reports_unsupported(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1280.), px(800.)),
                })),
                ..Default::default()
            },
            app,
            |w, cx| cx.new(|cx| TrialWorkspace::new(w, cx)),
        )
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            assert_eq!(this.mode, Mode::Media);
            // Dropping an unsupported file should show a clear notice, not stay silent.
            this.begin_import(vec![PathBuf::from("notes.txt")], window, cx);
            assert_eq!(this.mode, Mode::Media);
            assert!(
                !this.notice.text(false).is_empty(),
                "unsupported drop must surface a user-visible notice"
            );

            // Dropping a .jxr image while in Media mode must auto-switch to Mode::Image.
            this.begin_import(vec![PathBuf::from("photo.jxr")], window, cx);
            assert_eq!(this.mode, Mode::Image);
            assert!(this.notice.text(false).contains("图片处理"));
            this.cancel_workers();
            this.operation = None;
            this.pending_drops = None;

            // Dropping a .pdf while in Image mode must auto-switch to Mode::Pdf.
            this.begin_import(vec![PathBuf::from("slides.pdf")], window, cx);
            assert_eq!(this.mode, Mode::Pdf);
            assert!(this.notice.text(false).contains("PDF"));
            this.cancel_workers();
            this.operation = None;
            this.pending_drops = None;
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn image_target_size_unit_toggle_converts_between_kb_and_mb(cx: &mut TestAppContext) {
    let (handle, view) = cx.update(|app| {
        gpui_kit::init(app);
        gpui_kit::open_window(WindowOptions::default(), app, |w, cx| {
            cx.new(|cx| TrialWorkspace::new(w, cx))
        })
        .unwrap()
    });
    cx.update_window(handle, |_, window, app| {
        view.update(app, |this, cx| {
            this.change_mode(Mode::Image, window, cx);
            this.image_target_unit = ImageSizeUnit::Mb;
            this.set_field(IMAGE_TARGET, "1.5".into(), window, cx);
            this.apply_editor(cx);
            assert!((this.current().image_target_kib - 1536.0).abs() < 0.01);

            this.image_target_unit = ImageSizeUnit::Kb;
            this.load_editor(window, cx);
            assert_eq!(this.value(IMAGE_TARGET, cx), "1536");
        });
    })
    .unwrap();
}
