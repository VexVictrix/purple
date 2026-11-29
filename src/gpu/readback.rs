use crate::canvas::PixelBuffer;
use crate::gpu::Gpu;
use crate::prim::Dimensions;
use crate::{Error, Result};

/// Copy a whole `Rgba8Unorm` texture back into CPU memory.
///
/// Slow by nature (it waits for the GPU); meant for screenshots, tests and
/// tools, not per-frame work.
pub(crate) async fn read_texture(gpu: &Gpu, texture: &wgpu::Texture, size: Dimensions<u32>) -> Result<PixelBuffer> {
	let device = gpu.device();
	let unpadded_row = size.width * 4;
	let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
	let padded_row = unpadded_row.div_ceil(align) * align;

	let buffer = device.create_buffer(&wgpu::BufferDescriptor {
		label: Some("purple readback"),
		size: padded_row as u64 * size.height as u64,
		usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
		mapped_at_creation: false,
	});

	let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
		label: Some("purple readback"),
	});
	encoder.copy_texture_to_buffer(
		wgpu::TexelCopyTextureInfo {
			texture,
			mip_level: 0,
			origin: wgpu::Origin3d::ZERO,
			aspect: wgpu::TextureAspect::All,
		},
		wgpu::TexelCopyBufferInfo {
			buffer: &buffer,
			layout: wgpu::TexelCopyBufferLayout {
				offset: 0,
				bytes_per_row: Some(padded_row),
				rows_per_image: Some(size.height),
			},
		},
		wgpu::Extent3d {
			width: size.width,
			height: size.height,
			depth_or_array_layers: 1,
		},
	);
	gpu.submit([encoder.finish()]);

	let (tx, rx) = futures_channel::oneshot::channel();
	buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
		let _ = tx.send(result);
	});
	// Native backends only make progress when polled; on the web the
	// browser drives the callback and we just await it.
	#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
	device
		.poll(wgpu::PollType::wait_indefinitely())
		.map_err(|e| Error::Readback(e.to_string()))?;
	rx.await
		.map_err(|_| Error::Readback("map callback dropped".into()))?
		.map_err(|e| Error::Readback(e.to_string()))?;

	let mut data = Vec::with_capacity((unpadded_row * size.height) as usize);
	{
		let mapped = buffer
			.slice(..)
			.get_mapped_range()
			.map_err(|e| Error::Readback(e.to_string()))?;
		for row in mapped.chunks_exact(padded_row as usize) {
			data.extend_from_slice(&row[..unpadded_row as usize]);
		}
	}
	buffer.unmap();
	PixelBuffer::from_vec(size.width, size.height, data)
}
