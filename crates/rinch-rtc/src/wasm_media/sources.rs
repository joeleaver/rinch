//! App-fed sources on the web: video through a hidden canvas's
//! `captureStream`, audio through an `AudioContext` (an AudioWorklet
//! where the browser has one).

use super::*;

pub(crate) fn open_video_source(
    key: u64,
    o: VideoSourceOptions,
    w: VideoSourceWriter,
) -> Result<(), MediaError> {
    let backend = |e: JsValue| MediaError::Backend(js_err(&e));
    let doc = document().ok_or_else(|| MediaError::NotSupported("no document".into()))?;
    let canvas: HtmlCanvasElement = doc
        .create_element("canvas")
        .map_err(backend)?
        .unchecked_into();
    canvas.set_width(o.width.max(1));
    canvas.set_height(o.height.max(1));
    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(backend)?
        .ok_or_else(|| MediaError::NotSupported("canvas 2d".into()))?
        .unchecked_into();
    // Black until the first frame.
    ctx.set_fill_style_str("#000");
    ctx.fill_rect(0.0, 0.0, o.width as f64, o.height as f64);
    let fps = o.fps.clamp(1, 120);
    let stream = canvas
        .capture_stream_with_frame_request_rate(fps as f64)
        .map_err(|e| MediaError::NotSupported(format!("canvas.captureStream: {}", js_err(&e))))?;
    let track = first_track(&stream, MediaKind::Video)
        .ok_or_else(|| MediaError::Backend("captureStream gave no track".into()))?;

    // putImageData has to run here, on the UI thread: a timer copies the
    // writer's latest frame in when it is a new one.
    let last = Cell::new(0u64);
    let slot = w.slot.clone();
    let tick = Closure::<dyn FnMut()>::new(move || {
        let seq = slot.seq.load(Ordering::Acquire);
        if seq == last.get() {
            return;
        }
        last.set(seq);
        let Ok(guard) = slot.latest.lock() else {
            return;
        };
        let Some((rgba, fw, fh)) = guard.as_ref() else {
            return;
        };
        if canvas.width() != *fw || canvas.height() != *fh {
            canvas.set_width(*fw);
            canvas.set_height(*fh);
        }
        let img = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
            wasm_bindgen::Clamped(rgba.as_slice()),
            *fw,
            *fh,
        );
        if let Ok(img) = img
            && ctx.put_image_data(&img, 0.0, 0.0).is_ok()
        {
            slot.taken.fetch_add(1, Ordering::Relaxed);
        }
    });
    let timer = window()
        .ok_or_else(|| MediaError::NotSupported("no window".into()))?
        .set_interval_with_callback_and_timeout_and_arguments_0(
            tick.as_ref().unchecked_ref(),
            (1000 / fps) as i32,
        )
        .map_err(backend)?;
    keep_local(key, track, Some(Source::Canvas { timer, _tick: tick }));
    Ok(())
}

/// The AudioWorklet processor an app-fed audio source plays through. It
/// keeps at most one second queued.
const WORKLET_SOURCE: &str = r#"
class RinchRtcSource extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.channels = options.processorOptions.channels;
    this.cap = options.processorOptions.cap;
    this.chunks = [];
    this.offset = 0;
    this.queued = 0;
    this.port.onmessage = (e) => {
      this.chunks.push(e.data);
      this.queued += e.data.length;
      while (this.queued - this.offset > this.cap && this.chunks.length > 1) {
        this.queued -= this.chunks[0].length;
        this.chunks.shift();
        this.offset = 0;
      }
    };
  }
  process(inputs, outputs) {
    const out = outputs[0];
    const n = out[0].length;
    for (let i = 0; i < n; i++) {
      for (let c = 0; c < out.length; c++) {
        let v = 0;
        if (c < this.channels && this.chunks.length > 0) {
          v = this.chunks[0][this.offset];
          this.offset++;
          if (this.offset >= this.chunks[0].length) {
            this.queued -= this.chunks[0].length;
            this.chunks.shift();
            this.offset = 0;
          }
        }
        out[c][i] = v;
      }
      // A source with more channels than the output: skip the extras.
      for (let c = out.length; c < this.channels && this.chunks.length > 0; c++) {
        this.offset++;
        if (this.offset >= this.chunks[0].length) {
          this.queued -= this.chunks[0].length;
          this.chunks.shift();
          this.offset = 0;
        }
      }
    }
    return true;
  }
}
registerProcessor("rinch-rtc-source", RinchRtcSource);
"#;

/// Take up to `max` samples off the queue.
fn drain(queue: &AudioQueue, max: usize) -> Vec<f32> {
    let Ok(mut q) = queue.samples.lock() else {
        return Vec::new();
    };
    let n = q.len().min(max);
    queue.taken.fetch_add(n as u64, Ordering::Relaxed);
    q.drain(..n).collect()
}

pub(crate) fn open_audio_source(
    key: u64,
    o: AudioSourceOptions,
    w: AudioSourceWriter,
) -> Result<(), MediaError> {
    let backend = |e: JsValue| MediaError::Backend(js_err(&e));
    let opts = AudioContextOptions::new();
    opts.set_sample_rate(o.sample_rate as f32);
    let ctx = AudioContext::new_with_context_options(&opts)
        .map_err(|e| MediaError::NotSupported(format!("AudioContext: {}", js_err(&e))))?;
    let dest: MediaStreamAudioDestinationNode =
        ctx.create_media_stream_destination().map_err(backend)?;
    let track = first_track(&dest.stream(), MediaKind::Audio)
        .ok_or_else(|| MediaError::Backend("no audio track from the destination".into()))?;
    let channels = u32::from(w.queue.channels);
    // A context made outside a user gesture starts suspended and sends
    // silence, with no error, while the track reads `live`. Ask it to run;
    // if the browser holds it, `LocalTrack::status` says
    // `WaitingForGesture` and the page's next click, tap or key press
    // resumes it.
    quiet(ctx.resume());
    let gesture: Rc<RefCell<Option<JsCallback>>> = Rc::default();
    if ctx.state() != web_sys::AudioContextState::Running {
        let c = ctx.clone();
        let cb = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| quiet(c.resume()));
        if let Some(win) = window() {
            for ev in GESTURES {
                let _ = win.add_event_listener_with_callback_and_bool(
                    ev,
                    cb.as_ref().unchecked_ref(),
                    true,
                );
            }
        }
        *gesture.borrow_mut() = Some(cb);
    }
    let (c, g) = (ctx.clone(), Rc::downgrade(&gesture));
    let on_state = Closure::<dyn FnMut(JsValue)>::new(move |_e: JsValue| {
        if c.state() == web_sys::AudioContextState::Running
            && let Some(g) = g.upgrade()
            && let Some(cb) = g.borrow_mut().take()
        {
            remove_gesture_listener(&cb);
            // Dropped after this call: it may be on the stack.
            wasm_bindgen_futures::spawn_local(async move { drop(cb) });
        }
    });
    ctx.set_onstatechange(Some(on_state.as_ref().unchecked_ref()));

    // The ScriptProcessorNode path: synchronous, so the track exists with
    // its source attached. (An AudioWorklet module loads asynchronously;
    // see `upgrade_to_worklet`.)
    let proc = ctx
        .create_script_processor_with_buffer_size_and_number_of_input_channels_and_number_of_output_channels(
            1024, 0, channels,
        )
        .map_err(backend)?;
    let queue = w.queue.clone();
    let process = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
        let Ok(e) = e.dyn_into::<AudioProcessingEvent>() else {
            return;
        };
        let Ok(out) = e.output_buffer() else { return };
        let frames = out.length() as usize;
        let ch = out.number_of_channels() as usize;
        let samples = drain(&queue, frames * ch);
        for c in 0..ch {
            let mut plane = vec![0.0f32; frames];
            for (i, v) in plane.iter_mut().enumerate() {
                if let Some(s) = samples.get(i * ch + c) {
                    *v = *s;
                }
            }
            let _ = out.copy_to_channel(&plane, c as i32);
        }
    });
    proc.set_onaudioprocess(Some(process.as_ref().unchecked_ref()));
    proc.connect_with_audio_node(&dest).map_err(backend)?;
    keep_local(
        key,
        track,
        Some(Source::Audio {
            ctx: ctx.clone(),
            node: proc.clone().unchecked_into(),
            _process: Some(process),
            timer: None,
            _pump: None,
            _on_state: on_state,
            gesture,
        }),
    );
    wasm_bindgen_futures::spawn_local(upgrade_to_worklet(key, ctx, dest, channels, w));
    Ok(())
}

/// Swap the ScriptProcessorNode for an AudioWorkletNode once the module has
/// loaded (where the browser has AudioWorklet); keep the processor if not.
async fn upgrade_to_worklet(
    key: u64,
    ctx: AudioContext,
    dest: MediaStreamAudioDestinationNode,
    channels: u32,
    w: AudioSourceWriter,
) {
    let Ok(worklet) = ctx.audio_worklet() else {
        return;
    };
    let parts: Array = [JsValue::from_str(WORKLET_SOURCE)].into_iter().collect();
    let bag = web_sys::BlobPropertyBag::new();
    bag.set_type("application/javascript");
    let Ok(blob) = web_sys::Blob::new_with_str_sequence_and_options(&parts, &bag) else {
        return;
    };
    let Ok(url) = web_sys::Url::create_object_url_with_blob(&blob) else {
        return;
    };
    let loaded = match worklet.add_module(&url) {
        Ok(p) => JsFuture::from(p).await,
        Err(e) => Err(e),
    };
    let _ = web_sys::Url::revoke_object_url(&url);
    if let Err(e) = loaded {
        tracing::debug!(
            "rinch-rtc: AudioWorklet unavailable, keeping ScriptProcessor: {}",
            js_err(&e)
        );
        return;
    }
    // Still the same source? (stopped or dropped meanwhile: nothing to do)
    let current = LOCAL_WEB.with(|l| {
        l.borrow()
            .get(&key)
            .and_then(|lw| match &lw.source {
                Some(Source::Audio { ctx: c, .. }) => Some(Object::is(c, &ctx)),
                _ => None,
            })
            .unwrap_or(false)
    });
    if !current {
        return;
    }
    let opts = web_sys::AudioWorkletNodeOptions::new();
    opts.set_number_of_inputs(0);
    opts.set_number_of_outputs(1);
    let out_ch: Array = [JsValue::from(channels)].into_iter().collect();
    opts.set_output_channel_count(&out_ch);
    let po = Object::new();
    let cap = w.queue.sample_rate as usize * channels as usize;
    let _ = Reflect::set(&po, &"channels".into(), &channels.into());
    let _ = Reflect::set(&po, &"cap".into(), &(cap as u32).into());
    opts.set_processor_options(Some(&po));
    let Ok(node) = web_sys::AudioWorkletNode::new_with_options(&ctx, "rinch-rtc-source", &opts)
    else {
        return;
    };
    let Ok(port) = node.port() else { return };
    if node.connect_with_audio_node(&dest).is_err() {
        return;
    }
    // The pump: every 10 ms, hand what the writer queued to the worklet.
    let queue = w.queue.clone();
    let pump = Closure::<dyn FnMut()>::new(move || {
        let samples = drain(&queue, usize::MAX);
        if !samples.is_empty() {
            let arr = js_sys::Float32Array::from(samples.as_slice());
            let _ = port.post_message(&arr);
        }
    });
    let Some(timer) = window().and_then(|w| {
        w.set_interval_with_callback_and_timeout_and_arguments_0(pump.as_ref().unchecked_ref(), 10)
            .ok()
    }) else {
        let _ = node.disconnect();
        return;
    };
    LOCAL_WEB.with(|l| {
        if let Some(lw) = l.borrow_mut().get_mut(&key)
            && let Some(Source::Audio {
                node: n,
                _process,
                timer: t,
                _pump,
                ..
            }) = &mut lw.source
        {
            if let Some(p) = n.dyn_ref::<ScriptProcessorNode>() {
                p.set_onaudioprocess(None);
            }
            let _ = n.disconnect();
            *n = node.unchecked_into();
            *_process = None;
            *t = Some(timer);
            *_pump = Some(pump);
        }
    });
}
