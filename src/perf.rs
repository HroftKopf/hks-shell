//! Opt-in CPU wall-clock profiling. No per-frame terminal I/O.
use std::{cell::RefCell,sync::OnceLock,time::{Instant,Duration}};
const LIMIT:usize=2048;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Stage {Configure,Resize,Refresh,Blur,Acquire,Uniforms,Glyphs,Encode,Submit,Present,Frame,Swapchain,Visual,PresentInterval,CallbackInterval}
const STAGES:[Stage;15]=[Stage::Configure,Stage::Resize,Stage::Refresh,Stage::Blur,Stage::Acquire,Stage::Uniforms,Stage::Glyphs,Stage::Encode,Stage::Submit,Stage::Present,Stage::Frame,Stage::Swapchain,Stage::Visual,Stage::PresentInterval,Stage::CallbackInterval];
struct Samples {values:[Vec<f64>;15],last:Instant}
thread_local!{static SAMPLES:RefCell<Samples>=RefCell::new(Samples{values:std::array::from_fn(|_|Vec::new()),last:Instant::now()});}
fn enabled()->bool {static ON:OnceLock<bool>=OnceLock::new();*ON.get_or_init(||std::env::var_os("HKS_PROFILE").is_some())}
pub struct Span {stage:Stage,start:Option<Instant>}
pub fn span(stage:Stage)->Span {Span{stage,start:enabled().then(Instant::now)}}
impl Drop for Span {
    fn drop(&mut self) {
        if let Some(start)=self.start {
            let elapsed=start.elapsed().as_secs_f64()*1000.0;
            SAMPLES.with(|s|{let mut s=s.borrow_mut();let v=&mut s.values[self.stage as usize];
                if v.len()<LIMIT {v.push(elapsed);}s.last=Instant::now();});
        }
    }
}
pub fn report_if_idle() {
    gpu_report_if_due();
    if !enabled(){return;}
    SAMPLES.with(|s| {
        let mut s=s.borrow_mut();
        if s.last.elapsed()<Duration::from_millis(250) {return;}
        report_samples(&mut s);
    });
}
pub fn report() {if enabled(){SAMPLES.with(|s|report_samples(&mut s.borrow_mut()));}GPU_SAMPLES.with(|s|gpu_report(&mut s.borrow_mut()));}
fn report_samples(s:&mut Samples) {
    if s.values.iter().all(Vec::is_empty){return;}
    eprintln!("[perf] CPU wall time in ms; nested spans are not additive");
    for (stage,v) in STAGES.into_iter().zip(&mut s.values) {
        if v.is_empty(){continue;}
        v.sort_by(f64::total_cmp);
        let n=v.len();let avg=v.iter().sum::<f64>()/n as f64;
        let p95=v[((n-1)*95+99)/100];
        eprintln!("[perf] {stage:?} n={n} avg={avg:.3} p95={p95:.3} max={:.3}",v[n-1]);
        v.clear();
    }
}

struct GpuSamples {values:[Vec<f64>;4],last:Instant}
thread_local!{static GPU_SAMPLES:RefCell<GpuSamples>=RefCell::new(GpuSamples{values:std::array::from_fn(|_|Vec::new()),last:Instant::now()});}
pub fn gpu_sample(stage:usize,ms:f64){GPU_SAMPLES.with(|s|{let mut s=s.borrow_mut();let v=&mut s.values[stage];if v.len()<LIMIT {v.push(ms);}});}
fn gpu_report_if_due(){GPU_SAMPLES.with(|s|{let mut s=s.borrow_mut();if s.last.elapsed()>=Duration::from_secs(2){gpu_report(&mut s);}});}
fn gpu_report(s:&mut GpuSamples){
    s.last=Instant::now();
    for (name,v) in ["Scene","Transition","DirectTotal","EffectTotal"].into_iter().zip(&mut s.values){
        if v.is_empty(){continue;}
        v.sort_by(f64::total_cmp);let n=v.len();let avg=v.iter().sum::<f64>()/n as f64;
        eprintln!("[gpu] {name} n={n} avg={avg:.3} p95={:.3} max={:.3} ms",v[((n-1)*95+99)/100],v[n-1]);v.clear();
    }
}

/// Client-side interval, not actual display presentation feedback. Idle gaps
/// reset the sequence, including gaps across independent animation bursts.
pub fn frame_interval(stage:Stage,last:&mut Option<Instant>,now:Instant,animating:bool){
    if !enabled() || !animating {*last=None;return;}
    if let Some(previous)=last.replace(now){
        let dt=now.saturating_duration_since(previous);
        if dt<=Duration::from_millis(100){
            SAMPLES.with(|s|{let mut s=s.borrow_mut();let v=&mut s.values[stage as usize];if v.len()<LIMIT {v.push(dt.as_secs_f64()*1000.0);}s.last=now;});
        }
    }
}
