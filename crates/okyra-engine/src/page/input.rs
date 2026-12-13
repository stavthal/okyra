//! Richer mouse and clipboard input: double and right clicks, drag and
//! drop, and pasting html. Each is one step instead of an `evaluate` that
//! fakes the events, which costs a model turn to write and often misses the
//! ones a page listens for.

use std::time::Duration;

use serde_json::{Value, json};

use super::{ELEMENTS_JS, FIND_JS, Page, parse_point, point};
use crate::{Error, Result, upload};

/// Mouse moves between press and release, so libraries that wait for the
/// pointer to travel a few pixels before they start a drag see it travel.
const DRAG_STEPS: u32 = 10;
/// Pause between those moves, about one frame.
const DRAG_STEP_PAUSE: Duration = Duration::from_millis(16);

/// Called as (lib, from, x, y), with `to` already located at x, y. A source
/// inside an element marked `draggable="true"` gets the HTML5 events a
/// person's drag fires, sharing one DataTransfer, so data set in dragstart
/// is there in drop: dragstart, drag, dragenter and dragover on what is at
/// x, y, then drop when dragover allowed it, then dragend. Returns
/// `{ via: "html5", handled }`, handled when dragover allowed the drop.
/// Any other source returns `{ via: "pointer", x, y }`, its middle, for real mouse
/// events. Null when `from` is missing.
const DRAG_JS: &str = r#"async (lib, from, x, y) => {
  const el = lib.find(from);
  if (!el || !el.isConnected) return null;
  const source = el.closest('[draggable="true" i]');
  const r = (source || el).getBoundingClientRect();
  const sx = r.x + r.width / 2, sy = r.y + r.height / 2;
  if (!source) return { via: "pointer", x: sx, y: sy };
  const data = new DataTransfer();
  const at = (cx, cy) => ({ bubbles: true, cancelable: true, composed: true, dataTransfer: data, clientX: cx, clientY: cy });
  if (!source.dispatchEvent(new DragEvent("dragstart", at(sx, sy)))) {
    return { via: "html5", handled: false, refused: true };
  }
  // Pages often redraw on dragstart, so the drop target is read after.
  await new Promise((done) => setTimeout(done, 0));
  source.dispatchEvent(new DragEvent("drag", at(x, y)));
  const target = lib.atPoint(x, y) || document.body;
  target.dispatchEvent(new DragEvent("dragenter", at(x, y)));
  // A drop happens where dragover was cancelled; its handler need not
  // cancel the drop itself, so the cancelled dragover is what counts.
  const handled = !target.dispatchEvent(new DragEvent("dragover", at(x, y)));
  if (handled) target.dispatchEvent(new DragEvent("drop", at(x, y)));
  else target.dispatchEvent(new DragEvent("dragleave", at(x, y)));
  source.dispatchEvent(new DragEvent("dragend", at(x, y)));
  return { via: "html5", handled };
}"#;

impl Page {
    /// Presses and releases `button` at the target `count` times, as a
    /// person's click, double click or right click.
    pub(super) async fn click_as(&self, target: &str, button: &str, count: u32) -> Result<()> {
        let (x, y) = point(&self.locate(target).await?);
        self.show_action(true, Some((x, y))).await;
        self.move_mouse(x, y).await?;
        for n in 1..=count {
            for kind in ["mousePressed", "mouseReleased"] {
                self.call(
                    "Input.dispatchMouseEvent",
                    json!({ "type": kind, "x": x, "y": y, "button": button, "clickCount": n }),
                )
                .await?;
            }
        }
        Ok(())
    }

    /// Drags `from` onto `to`: HTML5 events for a draggable source, real
    /// mouse press, moves and release for anything else.
    pub(super) async fn drag(&self, from: &str, to: &str) -> Result<Value> {
        self.locate(from).await?;
        let (x, y) = point(&self.locate(to).await?);
        // Locating `to` may have scrolled, so the source is read again here.
        let expression = format!("({DRAG_JS})({ELEMENTS_JS}, {}, {x}, {y})", json!(from));
        let reply = self.evaluate(&expression).await?;
        if reply.is_null() {
            return Err(Error::NotFound(from.to_owned()));
        }
        if reply["via"] == "html5" {
            if reply["refused"] == true {
                return Err(Error::Drag(format!(
                    "the page did not let {from} be dragged"
                )));
            }
            if reply["handled"] != true {
                return Err(Error::Drag(format!(
                    "nothing at {to} took the drop of {from}"
                )));
            }
            self.show_action(true, Some((x, y))).await;
            return Ok(json!({ "via": "html5" }));
        }
        let (sx, sy) = parse_point(from).unwrap_or_else(|| point(&reply));
        let (width, height) = self.window_size().await?;
        if !(0.0..width).contains(&sx) || !(0.0..height).contains(&sy) {
            return Err(Error::Drag(format!(
                "{from} and {to} do not fit on the screen together; scroll so both show, \
                 or drag in two steps"
            )));
        }
        self.show_action(true, Some((sx, sy))).await;
        self.move_mouse(sx, sy).await?;
        let press = |kind: &str, x: f64, y: f64, buttons: u32| json!({ "type": kind, "x": x, "y": y, "button": "left", "buttons": buttons, "clickCount": 1 });
        self.call("Input.dispatchMouseEvent", press("mousePressed", sx, sy, 1))
            .await?;
        for step in 1..=DRAG_STEPS {
            let f = f64::from(step) / f64::from(DRAG_STEPS);
            let (mx, my) = (sx + (x - sx) * f, sy + (y - sy) * f);
            tokio::time::sleep(DRAG_STEP_PAUSE).await;
            self.call("Input.dispatchMouseEvent", press("mouseMoved", mx, my, 1))
                .await?;
        }
        self.call("Input.dispatchMouseEvent", press("mouseReleased", x, y, 0))
            .await?;
        self.set_mouse(x, y);
        self.show_action(true, Some((x, y))).await;
        Ok(json!({ "via": "pointer" }))
    }

    async fn window_size(&self) -> Result<(f64, f64)> {
        let size = self.evaluate("[innerWidth, innerHeight]").await?;
        Ok((
            size[0].as_f64().unwrap_or_default(),
            size[1].as_f64().unwrap_or_default(),
        ))
    }

    /// Clicks the target, then pastes `html` and `text` into it. Returns
    /// how it got in: `paste` (a page handler took it), `insert_html` or
    /// `insert_text` (nothing did, so the content was inserted as typing).
    pub(super) async fn paste(
        &self,
        target: &str,
        text: Option<&str>,
        html: Option<&str>,
    ) -> Result<Value> {
        if text.is_none() && html.is_none() {
            return Err(Error::Paste("give text, html or both".to_owned()));
        }
        self.click_as(target, "left", 1).await?;
        let expression = format!(
            "({})({}, {}, {}, {}, {})",
            upload::PASTE_JS,
            upload::DELIVER_JS,
            *FIND_JS,
            json!(target),
            json!(html),
            json!(text)
        );
        let reply = self.evaluate(&expression).await?;
        if reply.is_null() {
            return Err(Error::NotFound(target.to_owned()));
        }
        if reply["via"] == "insert_text" {
            let plain = reply["text"].as_str().unwrap_or_default();
            self.call("Input.insertText", json!({ "text": plain }))
                .await?;
        }
        Ok(json!({ "via": reply["via"] }))
    }
}
