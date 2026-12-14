//! Apply a global Niri blur profile without rewriting unrelated KDL settings.
//! The last positional include overrides only the blur fields.
use std::{fs,io::{self,Write},path::{Path,PathBuf},process::Command};

const NAME:&str="hks-shell-system-glass.kdl";
const INCLUDE:&str="include \"hks-shell-system-glass.kdl\"";
const HEADER:&str="// Managed by hks-shell: system glass style\n";

fn profile(liquid:bool)->String{
    let (passes,offset)=if liquid{(1,"1.5")}else{(3,"3.0")};
    format!("{HEADER}blur {{\n    off false\n    passes {passes}\n    offset {offset}\n    noise 0.0\n    saturation 1.0\n}}\n")
}
fn main_path()->Result<PathBuf,String>{
    if let Some(path)=std::env::var_os("HKS_NIRI_CONFIG").filter(|p|!p.is_empty()){return Ok(path.into());}
    if let Some(path)=std::env::var_os("NIRI_CONFIG").filter(|p|!p.is_empty()){return Ok(path.into());}
    let base=std::env::var_os("XDG_CONFIG_HOME").filter(|p|!p.is_empty()).map(PathBuf::from)
        .or_else(||std::env::var_os("HOME").map(|h|PathBuf::from(h).join(".config")))
        .ok_or("Niri configuration directory unavailable")?;
    Ok(base.join("niri/config.kdl"))
}
fn stage(path:&Path,data:&str,permissions:Option<fs::Permissions>)->io::Result<()>{
    use std::os::unix::fs::OpenOptionsExt;
    let mut f=fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(path)?;
    let result=(||{if let Some(p)=permissions{f.set_permissions(p)?;}f.write_all(data.as_bytes())?;f.sync_all()})();
    if result.is_err(){let _=fs::remove_file(path);}
    result
}
fn install_main(original:&str,include:&str)->String{
    // Remove only our exact managed directive, not arbitrary includes or comments.
    let mut result=String::new();
    for line in original.split_inclusive('\n'){
        if line.trim()!=INCLUDE{result.push_str(line);}
    }
    if !result.ends_with('\n'){result.push('\n');}
    result.push_str(include);result.push('\n');result
}
pub(crate) fn apply(liquid:bool)->Result<(),String>{
    if std::env::var_os("NIRI_SOCKET").is_none(){return Err("Niri session not detected".into());}
    apply_to(&main_path()?,liquid)
}
fn apply_to(main:&Path,liquid:bool)->Result<(),String>{
    let err=|e:io::Error|e.to_string();
    let meta=fs::symlink_metadata(main).map_err(err)?;
    if !meta.file_type().is_file(){return Err("Niri config is not a regular file; set HKS_NIRI_CONFIG to the real config".into());}
    let parent=main.parent().filter(|p|!p.as_os_str().is_empty()).ok_or("Use an absolute Niri config path")?;
    let original=fs::read_to_string(main).map_err(err)?;
    let target=parent.join(NAME);
    let old_profile=match fs::symlink_metadata(&target){
        Ok(m) if m.file_type().is_file()=>{
            let s=fs::read_to_string(&target).map_err(err)?;
            if !s.starts_with(HEADER){return Err("Existing glass profile is not managed by hks-shell".into());}
            Some(s)
        },
        Ok(_)=>return Err("Glass profile is not a regular file".into()),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>None,
        Err(e)=>return Err(e.to_string()),
    };
    let next=profile(liquid);
    let next_main=install_main(&original,INCLUDE);
    let suffix=format!("{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    let tmp_name=format!(".hks-glass-{suffix}.kdl");
    let tmp_profile=parent.join(&tmp_name);
    let tmp_main=parent.join(format!(".hks-niri-{suffix}.kdl"));
    stage(&tmp_profile,&next,None).map_err(err)?;
    let result=(||->Result<(),String>{
        // Validate the full candidate config, including its original relative
        // includes, before touching the live config or managed profile.
        let candidate=install_main(&original,&format!("include \"{tmp_name}\""));
        stage(&tmp_main,&candidate,Some(meta.permissions())).map_err(err)?;
        let checked=Command::new("niri").arg("validate").arg("--config").arg(&tmp_main).output().map_err(err)?;
        if !checked.status.success(){
            let detail=String::from_utf8_lossy(&checked.stderr);
            return Err(format!("Niri validation failed: {}",detail.lines().last().unwrap_or("see niri validate")));
        }
        if fs::read_to_string(main).map_err(err)?!=original{return Err("Niri config changed externally; retry".into());}
        if fs::read_to_string(&target).ok()!=old_profile{return Err("Glass profile changed externally; retry".into());}
        if original!=next_main{
            let backup=parent.join("config.kdl.hks-shell-glass.bak");
            match stage(&backup,&original,Some(meta.permissions())){
                Ok(())=>{},
                Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{},
                Err(e)=>return Err(e.to_string()),
            }
            // Reuse the staged main file only after validation; the only
            // difference is the managed include's final filename.
            fs::remove_file(&tmp_main).map_err(err)?;
            stage(&tmp_main,&next_main,Some(meta.permissions())).map_err(err)?;
        }
        fs::rename(&tmp_profile,&target).map_err(err)?;
        if original!=next_main{fs::rename(&tmp_main,main).map_err(err)?;}
        Ok(())
    })();
    let _=fs::remove_file(&tmp_profile);
    let _=fs::remove_file(&tmp_main);
    result
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn both_profiles_enable_blur(){
        assert!(profile(true).contains("passes 1\n    offset 1.5"));
        assert!(profile(false).contains("passes 3\n    offset 3.0"));
        assert!(profile(true).contains("off false"));
    }
    #[test]fn managed_include_is_last_and_idempotent(){
        let src="// keep\nblur {\n    passes 5\n}\ninclude \"other.kdl\"\n";
        let result=install_main(src,INCLUDE);
        assert!(result.starts_with(src));assert!(result.ends_with(&format!("{INCLUDE}\n")));
        assert_eq!(install_main(&result,INCLUDE),result);
        assert_eq!(install_main(&format!("{INCLUDE}\n{src}"),INCLUDE),result);
    }
}
