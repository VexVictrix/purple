//! Which `<canvas>` a window uses on the web.
use web_sys::wasm_bindgen::JsCast;
use winit::platform::web::WindowAttributesExtWebSys;
use winit::window::WindowAttributes;

use crate::{Error, Result};

/// Decide which `<canvas>` a window uses and make sure it's in the page.
pub(crate) fn place_canvas(
	attrs: WindowAttributes,
	canvas_id: Option<&str>,
	adopted: Option<web_sys::HtmlCanvasElement>,
) -> Result<WindowAttributes> {
	let document = web_sys::window()
		.and_then(|w| w.document())
		.ok_or_else(|| Error::Window("no document".into()))?;
	let named = match canvas_id {
		Some(id) => Some(
			document
				.get_element_by_id(id)
				.ok_or_else(|| Error::Window(format!("no element with id=\"{id}\" in the page")))?,
		),
		None => None,
	};
	let to_js = |e: web_sys::wasm_bindgen::JsValue| Error::Window(format!("{e:?}"));
	Ok(match (adopted, named) {
		// WebGL2 canvas in place of the user's element, keeping its id, class and style.
		(Some(canvas), Some(element)) => {
			for name in ["id", "class", "style", "width", "height"] {
				if let Some(value) = element.get_attribute(name) {
					canvas.set_attribute(name, &value).map_err(to_js)?;
				}
			}
			if let Some(parent) = element.parent_node() {
				parent.replace_child(&canvas, &element).map_err(to_js)?;
			}
			attrs.with_canvas(Some(canvas))
		}
		(Some(canvas), None) => {
			let body = document.body().ok_or_else(|| Error::Window("no <body>".into()))?;
			body.append_child(&canvas).map_err(to_js)?;
			attrs.with_canvas(Some(canvas))
		}
		(None, Some(element)) => {
			let canvas = element.dyn_into::<web_sys::HtmlCanvasElement>().map_err(|_| {
				Error::Window(format!("element id=\"{}\" is not a <canvas>", canvas_id.unwrap_or("")))
			})?;
			attrs.with_canvas(Some(canvas))
		}
		(None, None) => attrs.with_append(true),
	})
}
