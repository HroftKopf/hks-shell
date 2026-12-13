//! Pulse-compatible sound controls. All server I/O runs off the Wayland thread.
use std::{io::{Read,Write},process::{Child,Command,Stdio},sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU8,Ordering},mpsc::{self,Receiver,Sender}},time::Duration};
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct Device {pub name:String,pub description:String,pub channels:Vec<(String,u32)>,pub muted:bool}
impl Device {
    pub fn volume(&self)->u32{self.channels.iter().map(|(_,v)|*v).max().unwrap_or(0).saturating_mul(100)/65536}
    pub fn stereo(&self)->bool{self.channels.len()==2&&self.channels[0].0=="front-left"&&self.channels[1].0=="front-right"}
    pub fn balance(&self)->f32{if !self.stereo(){return 0.5;}let l=self.channels[0].1 as f32;let r=self.channels[1].1 as f32;let m=l.max(r);if m==0.0{0.5}else{(1.0+(r-l)/m)*0.5}}
}
#[derive(Clone,Debug,Default,PartialEq,Eq)]
pub struct Snapshot{pub outputs:Vec<Device>,pub inputs:Vec<Device>,pub output:String,pub input:String,pub server:String,pub error:Option<String>}
impl Snapshot{
    pub fn device(&self,input:bool)->Option<&Device>{let (list,name)=if input{(&self.inputs,&self.input)}else{(&self.outputs,&self.output)};list.iter().find(|d|&d.name==name)}
}
fn run(args:&[&str])->Result<String,String>{
    let out=Command::new("timeout").args(["--kill-after=1s","2s","pactl"]).args(args).env("LC_ALL","C").stdin(Stdio::null()).output().map_err(|e|e.to_string())?;
    if !out.status.success(){let msg=String::from_utf8_lossy(&out.stderr).trim().to_owned();return Err(if msg.is_empty(){format!("pactl failed: {}",out.status)}else{msg});}
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn parse_devices(text:&str,input:bool)->Vec<Device>{
    let mut list=Vec::new();let mut d=Device::default();
    let finish=|d:&mut Device,list:&mut Vec<Device>|{if !d.name.is_empty()&&!(input&&d.name.ends_with(".monitor")){list.push(std::mem::take(d));}else{*d=Device::default();}};
    for line in text.lines(){
        let t=line.trim();
        if t.starts_with("Sink #")||t.starts_with("Source #"){finish(&mut d,&mut list);}
        else if let Some(v)=t.strip_prefix("Name: "){d.name=v.into();}
        else if let Some(v)=t.strip_prefix("Description: "){d.description=v.into();}
        else if let Some(v)=t.strip_prefix("Mute: "){d.muted=v=="yes";}
        else if let Some(v)=t.strip_prefix("Volume: "){
            d.channels=v.split(',').filter_map(|s|{let (name,value)=s.trim().split_once(':')?;Some((name.into(),value.split_whitespace().next()?.parse().ok()?))}).collect();
        }
    }
    finish(&mut d,&mut list);list
}
fn snapshot()->Result<Snapshot,String>{
    let info=run(&["info"])?;
    let value=|key:&str|info.lines().find_map(|l|l.strip_prefix(key)).unwrap_or("").trim().to_owned();
    Ok(Snapshot{outputs:parse_devices(&run(&["list","sinks"])?,false),inputs:parse_devices(&run(&["list","sources"])?,true),
        output:value("Default Sink:"),input:value("Default Source:"),server:value("Server Name:"),error:None})
}
#[derive(Clone,Debug)]
pub enum Action{Device(bool,String),Volume(bool,String,Vec<(String,u32)>,u32),Mute(bool,String,bool),Balance(String,u32,f32),Meter(Option<String>),Refresh}
fn apply(action:Action)->Result<(),String>{
    let kind=|input|if input{"source"}else{"sink"};
    match action{
        Action::Device(input,name)=>{run(&[&format!("set-default-{}",kind(input)),&name])?;}
        Action::Volume(input,name,channels,v)=>{
            let peak=channels.iter().map(|(_,v)|*v).max().unwrap_or(0);
            let target=v.min(100)*65536/100;
            let mut args=vec![format!("set-{}-volume",kind(input)),name];
            if peak==0||channels.is_empty(){args.push(target.to_string());}
            else{args.extend(channels.iter().map(|(_,v)|((u64::from(*v)*u64::from(target)+u64::from(peak)/2)/u64::from(peak)).to_string()));}
            let refs=args.iter().map(String::as_str).collect::<Vec<_>>();run(&refs)?;
        }
        Action::Mute(input,name,on)=>{run(&[&format!("set-{}-mute",kind(input)),&name,if on{"1"}else{"0"}])?;}
        Action::Balance(name,volume,b)=>{let b=b.clamp(0.0,1.0);let l=(volume as f32*(2.0*(1.0-b)).min(1.0)).round() as u32;let r=(volume as f32*(2.0*b).min(1.0)).round() as u32;run(&["set-sink-volume",&name,&format!("{l}%"),&format!("{r}%")])?;}
        _=>{}
    } Ok(())
}
struct Meter(Child);
impl Drop for Meter{fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
fn meter(name:&str,peak:Arc<AtomicU8>)->Result<Meter,String>{
    let mut child=Command::new("parec").args(["--raw","--format=s16le","--rate=8000","--channels=1","--latency-msec=80","--device",name]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e|e.to_string())?;
    let mut pipe=child.stdout.take().ok_or("Microphone stream unavailable")?;
    std::thread::spawn(move||{let mut buf=[0u8;1280];while pipe.read_exact(&mut buf).is_ok(){let max=buf.chunks_exact(2).map(|p|i16::from_le_bytes([p[0],p[1]]).unsigned_abs() as u32).max().unwrap_or(0);peak.store((max*100/32768).min(100) as u8,Ordering::Relaxed);}peak.store(0,Ordering::Relaxed);});
    Ok(Meter(child))
}
pub struct Audio{tx:Sender<Action>,rx:Receiver<Snapshot>,pub state:Snapshot,peak:Arc<AtomicU8>,pub measuring:bool,active:Arc<Mutex<Option<Meter>>>,wanted:Arc<AtomicBool>,alive:Arc<AtomicBool>,meter_source:Option<String>}
impl Drop for Audio{fn drop(&mut self){self.alive.store(false,Ordering::Release);self.stop_meter();}}
impl Audio{
    pub fn new()->Self{
        let (tx,commands)=mpsc::channel();let (updates,rx)=mpsc::channel();let peak=Arc::new(AtomicU8::new(0));let thread_peak=peak.clone();
        let active=Arc::new(Mutex::new(None::<Meter>));let wanted=Arc::new(AtomicBool::new(false));let alive=Arc::new(AtomicBool::new(true));
        let worker_active=active.clone();let worker_wanted=wanted.clone();let worker_alive=alive.clone();
        std::thread::spawn(move||{
            let mut error=None;
            while worker_alive.load(Ordering::Acquire){
                let mut s=snapshot().unwrap_or_else(|e|Snapshot{error:Some(e),..Default::default()});
                if let Some(e)=error.take(){s.error=Some(e);}
                if !worker_alive.load(Ordering::Acquire)||updates.send(s).is_err(){break;}
                match commands.recv_timeout(Duration::from_millis(1000)){
                    Ok(Action::Meter(name))=>{let mut active=worker_active.lock().unwrap();active.take();thread_peak.store(0,Ordering::Relaxed);if let Some(name)=name{if worker_alive.load(Ordering::Acquire)&&worker_wanted.load(Ordering::Acquire){match meter(&name,thread_peak.clone()){Ok(m)=>*active=Some(m),Err(e)=>error=Some(e)}}}}
                    Ok(a)=>{if matches!(&a,Action::Device(true,_)|Action::Mute(true,_,true)){worker_active.lock().unwrap().take();}if worker_alive.load(Ordering::Acquire){error=apply(a).err();}}
                    Err(mpsc::RecvTimeoutError::Timeout)=>{}
                    Err(mpsc::RecvTimeoutError::Disconnected)=>break,
                }
            }
            worker_active.lock().unwrap().take();
        });
        Self{tx,rx,state:Snapshot::default(),peak,measuring:false,active,wanted,alive,meter_source:None}
    }
    pub fn send(&mut self,a:Action){let _=self.tx.send(a);}
    fn stop_meter(&mut self){self.wanted.store(false,Ordering::Release);self.active.lock().unwrap().take();self.measuring=false;self.meter_source=None;self.peak.store(0,Ordering::Relaxed);}
    pub fn toggle_meter(&mut self){if self.measuring{self.stop_meter();}else if let Some(d)=self.state.device(true){if !d.muted{let name=d.name.clone();self.measuring=true;self.meter_source=Some(name.clone());self.wanted.store(true,Ordering::Release);self.send(Action::Meter(Some(name)));}}}
    pub fn level(&self)->u8{if self.measuring{self.peak.load(Ordering::Relaxed)}else{0}}
    pub fn poll(&mut self)->bool{let mut changed=false;while let Ok(s)=self.rx.try_recv(){changed|=s!=self.state;self.state=s;}if self.measuring&&(self.state.error.is_some()||self.state.device(true).is_none_or(|d|d.muted||Some(&d.name)!=self.meter_source.as_ref())){self.stop_meter();changed=true;}changed}
}
pub fn play(prefs:&crate::config::Sound){
    if prefs.alert_sound=="none"||prefs.alert_volume==0{return;}
    let frequency=match prefs.alert_sound.as_str(){"glass"=>880.0,"pop"=>420.0,_=>660.0};
    let volume=prefs.alert_volume.min(100)*65536/100;
    std::thread::spawn(move||{
        let Ok(mut child)=Command::new("timeout").args(["2s","pacat","--playback","--raw","--format=s16le","--rate=22050","--channels=1",&format!("--volume={volume}")]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()else{return;};
        if let Some(mut stdin)=child.stdin.take(){let mut data=Vec::with_capacity(4000);for i in 0..2205{let t=i as f32/22050.0;let env=(1.0-t/0.1).max(0.0).powi(2);let sample=((t*frequency*std::f32::consts::TAU).sin()*env*5000.0) as i16;data.extend(sample.to_le_bytes());}let _=stdin.write_all(&data);}
        let _=child.wait();
    });
}
#[cfg(test)]mod tests{use super::*;#[test]fn devices_and_balance(){let d=parse_devices("Sink #2\n Name: sink.a\n Description: Speakers\n Mute: no\n Volume: front-left: 32768 / 50% / 0 dB, front-right: 65536 / 100% / 0 dB\n",false);assert_eq!(d[0].description,"Speakers");assert_eq!(d[0].volume(),100);assert!(d[0].stereo());assert_eq!(d[0].balance(),0.75);assert!(parse_devices("Source #1\n Name: sink.a.monitor\n",true).is_empty());}}
