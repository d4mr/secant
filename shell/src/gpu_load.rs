//! How loaded the GPU is, for the frame log: this process's own GPU time
//! and how busy the whole GPU is.
//!
//! A frame's GPU span (its first pass's start to its last's end) is wall
//! time on a shared GPU: other apps' work runs inside it. The driver keeps
//! what each process actually used, and the accelerator how busy it is in
//! all, both in the IOKit registry (what `ioreg -c AGXDeviceUserClient`
//! shows). Our own time staying flat while the span grows and the GPU is
//! busy says the machine is loaded, not that our frames got heavier.

/// A reading of the GPU's load.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuLoad {
    /// Nanoseconds of GPU time this process has used, all told.
    pub own_ns: u64,
    /// How busy the whole GPU is, percent (the driver's own average).
    pub busy: Option<u32>,
}

/// Read the GPU's load now; `None` where the registry does not say.
#[cfg(target_os = "macos")]
pub fn sample() -> Option<GpuLoad> {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_core_foundation::{CFString, CFType};
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    use objc2_io_kit::{
        IOIteratorNext, IOObjectRelease, IORegistryEntryCreateCFProperty, IORegistryEntryGetChildIterator,
        IOServiceGetMatchingServices, IOServiceMatching, io_iterator_t, kIOMainPortDefault, kIOServicePlane,
    };

    /// A property of a registry entry, as the Foundation object it bridges to.
    fn property(entry: u32, key: &str) -> Option<Retained<AnyObject>> {
        let key = NSString::from_str(key);
        // SAFETY: NSString and CFString are toll-free bridged; the returned
        // CF object is owned (+1) and bridges to an NSObject likewise.
        unsafe {
            let key: &CFString = &*(Retained::as_ptr(&key).cast::<CFString>());
            let value = IORegistryEntryCreateCFProperty(entry, Some(key), None, 0)?;
            let raw: *const CFType = objc2_core_foundation::CFRetained::into_raw(value).as_ptr();
            Retained::from_raw(raw.cast_mut().cast::<AnyObject>())
        }
    }

    fn number(value: Option<&AnyObject>) -> Option<u64> {
        value?.downcast_ref::<NSNumber>().map(|n| n.unsignedLongLongValue())
    }

    let tag = format!("pid {},", std::process::id());
    let mut load = GpuLoad::default();
    let mut found = false;
    let mut accelerators: io_iterator_t = 0;
    // SAFETY: IOKit calls with valid out-pointers; every object an
    // iterator hands out, and each iterator, is released.
    unsafe {
        let matching = IOServiceMatching(c"IOAccelerator".as_ptr())?;
        let matching = objc2_core_foundation::CFRetained::cast_unchecked(matching);
        if IOServiceGetMatchingServices(kIOMainPortDefault, Some(matching), &mut accelerators) != 0 {
            return None;
        }
        loop {
            let accelerator = IOIteratorNext(accelerators);
            if accelerator == 0 {
                break;
            }
            if let Some(stats) = property(accelerator, "PerformanceStatistics")
                && let Some(stats) = stats.downcast_ref::<NSDictionary>()
                && let Some(busy) = number(stats.objectForKey(&NSString::from_str("Device Utilization %")).as_deref())
            {
                load.busy = Some(load.busy.unwrap_or(0).max(busy as u32));
            }
            let mut plane = [0 as std::ffi::c_char; 128];
            for (to, from) in plane.iter_mut().zip(kIOServicePlane.to_bytes()) {
                *to = *from as std::ffi::c_char;
            }
            let mut clients: io_iterator_t = 0;
            if IORegistryEntryGetChildIterator(accelerator, &mut plane, &mut clients) == 0 {
                loop {
                    let client = IOIteratorNext(clients);
                    if client == 0 {
                        break;
                    }
                    let ours = property(client, "IOUserClientCreator")
                        .and_then(|c| c.downcast_ref::<NSString>().map(|s| s.to_string().starts_with(&tag)))
                        .unwrap_or(false);
                    if ours
                        && let Some(usage) = property(client, "AppUsage")
                        && let Some(usage) = usage.downcast_ref::<NSArray>()
                    {
                        found = true;
                        for entry in usage.iter() {
                            if let Some(entry) = entry.downcast_ref::<NSDictionary>() {
                                load.own_ns += number(entry.objectForKey(&NSString::from_str("accumulatedGPUTime")).as_deref()).unwrap_or(0);
                            }
                        }
                    }
                    IOObjectRelease(client);
                }
                IOObjectRelease(clients);
            }
            IOObjectRelease(accelerator);
        }
        IOObjectRelease(accelerators);
    }
    (found || load.busy.is_some()).then_some(load)
}

#[cfg(not(target_os = "macos"))]
pub fn sample() -> Option<GpuLoad> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use secant::gpu::wgpu;

    #[test]
    fn our_own_gpu_time_grows_with_our_gpu_work() {
        let Ok(context) = secant::gpu::GpuContext::new() else { return };
        let before = super::sample().expect("the registry reports the GPU's load");
        assert!(before.busy.is_some_and(|b| b <= 100), "{before:?}");
        // Some real work: clear a large texture many times.
        let texture = context.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 4096, height: 4096, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        for _ in 0..20 {
            let mut encoder = context.device.create_command_encoder(&Default::default());
            for _ in 0..10 {
                drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::RED), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                }));
            }
            context.queue.submit([encoder.finish()]);
            let _ = context.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let after = super::sample().expect("the registry reports the GPU's load");
        assert!(after.own_ns > before.own_ns, "our GPU time grew: {before:?} then {after:?}");
        // And it is ours alone: idle, it stays put while other apps draw.
        std::thread::sleep(std::time::Duration::from_millis(300));
        let idle = super::sample().expect("the registry reports the GPU's load");
        assert_eq!(idle.own_ns, after.own_ns, "no work of ours, no time");
    }
}
