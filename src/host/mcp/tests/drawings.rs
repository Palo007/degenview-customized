//! The drawing kinds an AI client can add: each is marked as AI-made, can be listed, moved and
//! cleared, and a question to draw carries the planned drawings as data for the chart to show.

use super::pine::empty_workspace;
use super::*;
use crate::host::mcp::chart::{add_drawings, chart_drawings, clear_ai_drawings, edit_drawing};
use crate::host::mcp::confirmation::{ConfirmationHost, gate_command};
use crate::mcp::bridge::McpCommand;
use crate::mcp::chart::ChartCommand;
use crate::mcp::chart::drawings::{AnchorSpec, DrawingEdit, McpDrawingTool, NewDrawing, PriceSpec};
use crate::mcp::confirm::PENDING_TTL;
use crate::mcp::types::DrawingsStatus;
use crate::model::drawings::ghost::GHOST_ID_BASE;
use crate::model::{Anchor, Drawing, DrawingCommand, Tool};

const DAY: i64 = 86_400_000;
const T0: i64 = 1_760_918_400_000;

fn point(index: usize) -> AnchorSpec {
    AnchorSpec {
        time_ms: T0 + index as i64 * DAY,
        price: PriceSpec::Value(100.0 + (index % 3) as f64 * 4.0 + index as f64),
    }
}

fn spec(tool: McpDrawingTool, count: usize) -> NewDrawing {
    let points: Vec<AnchorSpec> = (0..count).map(point).collect();
    NewDrawing {
        tool,
        a: points[0],
        b: points.get(1).copied(),
        more: points.iter().skip(2).copied().collect(),
        patch: Default::default(),
        pane: None,
    }
}

/// Every kind this slice adds, with a point count that places it.
fn new_kinds() -> Vec<NewDrawing> {
    use McpDrawingTool as T;
    vec![
        spec(T::Ellipse, 2),
        spec(T::Circle, 2),
        spec(T::Triangle, 3),
        spec(T::Polyline, 5),
        spec(T::Path, 4),
        spec(T::Curve, 3),
        spec(T::AnchoredVwap, 1),
        spec(T::FixedRangeVolumeProfile, 2),
        spec(T::AnchoredVolumeProfile, 1),
    ]
}

fn workspace_with_chart() -> (ChartWorkspace, u64) {
    let ctx = eframe::egui::Context::default();
    let mut workspace = empty_workspace(3);
    let chart_id = workspace
        .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
        .chart_id;
    (workspace, chart_id)
}

fn users_line(workspace: &mut ChartWorkspace, chart_id: u64) -> u64 {
    let data = workspace.chart_data(chart_id).unwrap();
    let id = crate::mcp::chart::data::next_free_id(data.drawings, data.next_drawing_id);
    let anchor = |index: i64, price| Anchor {
        time_ms: T0 + index * DAY,
        price,
    };
    let line = Drawing::build(
        Tool::TrendLine,
        id,
        &[anchor(0, 100.0), anchor(3, 110.0)],
        Tool::TrendLine.default_style(),
    )
    .unwrap();
    workspace.apply_planned_drawings(chart_id, vec![DrawingCommand::Add(line)], id + 1);
    id
}

#[test]
fn every_new_kind_is_added_marked_listed_moved_and_cleared() {
    let (mut workspace, chart_id) = workspace_with_chart();
    let own = users_line(&mut workspace, chart_id);
    let kinds = new_kinds();
    let added = add_drawings(&mut workspace, chart_id, &kinds, None).unwrap();
    assert_eq!(added.status, DrawingsStatus::Added);
    assert_eq!(added.drawing_ids.len(), kinds.len());
    let tools: Vec<&str> = added.drawings.iter().map(|d| d.tool.as_str()).collect();
    assert_eq!(
        tools,
        [
            "ellipse",
            "circle",
            "triangle",
            "polyline",
            "path",
            "curve",
            "anchored_vwap",
            "fixed_range_volume_profile",
            "anchored_volume_profile"
        ]
    );
    let counts: Vec<usize> = added.drawings.iter().map(|d| d.anchor_count).collect();
    assert_eq!(counts, [2, 2, 3, 5, 4, 3, 1, 2, 1]);
    assert!(added.drawings.iter().all(|d| d.ai && d.editable));

    // The listing marks the AI ones, and `only_ai` leaves the user's own out.
    let all = chart_drawings(&mut workspace, chart_id, false).unwrap();
    assert_eq!(all.total, kinds.len() + 1);
    let mine: Vec<_> = all.drawings.iter().filter(|d| !d.ai).collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].drawing_id, own.to_string());
    let only = chart_drawings(&mut workspace, chart_id, true).unwrap();
    assert_eq!(only.total, kinds.len());
    assert!(only.drawings.iter().all(|d| d.ai));

    // Points move kind by kind, with the count the drawing has; a wrong count is refused.
    for info in &added.drawings {
        let id: u64 = info.drawing_id.parse().unwrap();
        let moved: Vec<AnchorSpec> = (0..info.anchor_count)
            .map(|index| point(index + 20))
            .collect();
        let edit = |points| DrawingEdit {
            drawing_id: id,
            a: None,
            b: None,
            points: Some(points),
            patch: Default::default(),
            hidden: None,
        };
        let mut too_many = moved.clone();
        too_many.push(point(40));
        assert!(
            edit_drawing(&mut workspace, chart_id, &edit(too_many)).is_err(),
            "{}: one point too many",
            info.tool
        );
        let changed = edit_drawing(&mut workspace, chart_id, &edit(moved)).unwrap();
        assert_eq!(changed.status, DrawingsStatus::Updated, "{}", info.tool);
        let now = &changed.drawings[0];
        assert_eq!(
            now.anchors[0].time,
            crate::mcp::chart::data::iso(T0 + 20 * DAY)
        );
        assert!(now.ai, "{} is still AI-made after a move", info.tool);
    }

    // Clearing takes the AI drawings and nothing else; a second clear has nothing to do.
    let cleared = clear_ai_drawings(&mut workspace, chart_id).unwrap();
    assert_eq!(cleared.status, DrawingsStatus::Removed);
    assert_eq!(cleared.drawing_ids.len(), kinds.len());
    let left = chart_drawings(&mut workspace, chart_id, false).unwrap();
    assert_eq!(left.total, 1);
    assert_eq!(left.drawings[0].drawing_id, own.to_string());
    let again = clear_ai_drawings(&mut workspace, chart_id).unwrap();
    assert_eq!(again.status, DrawingsStatus::Unchanged);
}

fn folders_of(workspace: &ChartWorkspace, chart_id: u64) -> Vec<(u64, String)> {
    let data = workspace.chart_data(chart_id).unwrap();
    let mut found: Vec<(u64, String)> = Vec::new();
    for tag in data
        .drawings
        .iter()
        .filter_map(|drawing| drawing.filing())
        .flat_map(|filing| filing.groups.iter())
    {
        if !found.iter().any(|(id, _)| *id == tag.id) {
            found.push((tag.id, tag.name.clone()));
        }
    }
    found
}

fn members_of(drawings: &[crate::model::drawings::Drawing], group: u64) -> usize {
    drawings
        .iter()
        .filter(|drawing| drawing.filing().is_some_and(|filing| filing.is_in(group)))
        .count()
}

#[test]
fn a_named_folder_is_made_and_holds_the_whole_set_tagged_as_ai() {
    let (mut workspace, chart_id) = workspace_with_chart();
    let kinds = new_kinds();
    add_drawings(
        &mut workspace,
        chart_id,
        &kinds,
        Some("Elliott \u{b7} BTCUSDT 1D"),
    )
    .unwrap();
    let folders = folders_of(&workspace, chart_id);
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].1, "Elliott \u{b7} BTCUSDT 1D");
    let data = workspace.chart_data(chart_id).unwrap();
    assert_eq!(members_of(data.drawings, folders[0].0), kinds.len());
    assert!(data.drawings.iter().all(|drawing| drawing.ai()));
}

#[test]
fn an_existing_folder_of_that_name_is_reused_and_a_blank_name_files_nothing() {
    let (mut workspace, chart_id) = workspace_with_chart();
    let kinds = new_kinds();
    add_drawings(&mut workspace, chart_id, &kinds[..2], Some("Run")).unwrap();
    add_drawings(&mut workspace, chart_id, &kinds[2..4], Some("Run")).unwrap();
    let folders = folders_of(&workspace, chart_id);
    assert_eq!(folders.len(), 1, "{folders:?}");
    let data = workspace.chart_data(chart_id).unwrap();
    assert_eq!(members_of(data.drawings, folders[0].0), 4);
    add_drawings(&mut workspace, chart_id, &kinds[4..5], Some("  ")).unwrap();
    assert_eq!(folders_of(&workspace, chart_id).len(), 1);
}

#[test]
fn a_question_to_draw_carries_what_it_would_draw_as_plain_data() {
    let (mut workspace, chart_id) = workspace_with_chart();
    let kinds = new_kinds();
    let summary = confirmation::add_drawings(&workspace, chart_id, &kinds, None).unwrap();
    assert_eq!(
        summary.operation,
        crate::model::mcp::operation::Operation::DrawOnChart
    );
    assert!(
        summary
            .target
            .starts_with("9 drawings (Ellipse, Circle, Triangle"),
        "{}",
        summary.target
    );
    let ghost = summary
        .ghost
        .as_ref()
        .expect("planned drawings travel with it");
    assert_eq!((ghost.workspace_id, ghost.chart_id), (3, chart_id));
    assert_eq!(ghost.drawings.len(), kinds.len());
    assert!(
        ghost
            .drawings
            .iter()
            .all(|d| d.id() >= GHOST_ID_BASE && d.ai())
    );
    // Asking changed nothing on the chart.
    assert_eq!(
        chart_drawings(&mut workspace, chart_id, false)
            .unwrap()
            .total,
        0
    );

    // A drawing that cannot be placed is refused before anyone is asked.
    let mut bad = spec(McpDrawingTool::Ellipse, 2);
    bad.b = Some(bad.a);
    assert!(confirmation::add_drawings(&workspace, chart_id, &[bad], None).is_err());

    // A change shows the drawing as it would be, under an id no chart hands out.
    let added = add_drawings(&mut workspace, chart_id, &kinds[..1], None).unwrap();
    let id: u64 = added.drawing_ids[0].parse().unwrap();
    let edit = DrawingEdit {
        drawing_id: id,
        a: Some(point(7)),
        b: None,
        points: None,
        patch: Default::default(),
        hidden: None,
    };
    let change = confirmation::edit_drawing(&workspace, chart_id, &edit).unwrap();
    let ghost = change.ghost.expect("the changed drawing");
    assert_eq!(ghost.drawings.len(), 1);
    assert!(ghost.drawings[0].id() >= GHOST_ID_BASE);
    assert_eq!(ghost.drawings[0].anchors()[0].time_ms, T0 + 7 * DAY);
}

#[test]
fn a_ghost_is_there_while_the_question_is_open_and_gone_when_it_is_answered_or_expires() {
    let (workspace, chart_id) = workspace_with_chart();
    let store = store();
    let mcp = host(&store);
    let confirmations = Mutex::new(ConfirmationHost::new(mcp.shared()));
    let specs = new_kinds();
    let command = McpCommand::Chart(ChartCommand::AddDrawings {
        workspace_id: 3,
        chart_id,
        drawings: specs.clone(),
        folder: None,
    });
    let ask = |now: Instant| {
        gate_command(
            &confirmations,
            now,
            "client",
            "Claude",
            true,
            &command,
            || confirmation::add_drawings(&workspace, chart_id, &specs, None),
        )
    };
    let now = Instant::now();
    assert!(matches!(ask(now), Err(McpError::ConfirmationRequired(_))));
    let ghosts = confirmations.lock().unwrap().ghosts(now);
    assert_eq!(ghosts.len(), 1);
    assert_eq!(ghosts[0].drawings.len(), specs.len());

    let id = confirmations.lock().unwrap().pending(now)[0].id;
    confirmations.lock().unwrap().deny(now, id);
    assert!(
        confirmations.lock().unwrap().ghosts(now).is_empty(),
        "answered"
    );

    assert!(matches!(
        ask(now + Duration::from_secs(400)),
        Err(McpError::ConfirmationRequired(_))
    ));
    let later = now + Duration::from_secs(400);
    assert_eq!(confirmations.lock().unwrap().ghosts(later).len(), 1);
    assert!(
        confirmations
            .lock()
            .unwrap()
            .ghosts(later + PENDING_TTL + Duration::from_secs(1))
            .is_empty(),
        "timed out"
    );
}
