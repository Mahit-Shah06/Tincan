use crate::voice::BLOCK;

#[cfg(all(target_arch = "x86_64", not(target_os = "android")))]
pub struct Hush(dfn3_rs::Denoiser);

#[cfg(all(target_arch = "x86_64", not(target_os = "android")))]
impl Hush {
    pub fn is_quick() -> bool {
        is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") && is_x86_feature_detected!("f16c")
    }

    pub fn new() -> Option<Self> {
        Self::is_quick().then(|| Self(dfn3_rs::Denoiser::new()))
    }

    pub fn quieten(&mut self, block: &mut [f32; BLOCK]) {
        self.0.process_frame(block);
    }
}

#[cfg(not(all(target_arch = "x86_64", not(target_os = "android"))))]
pub enum Hush {}

#[cfg(not(all(target_arch = "x86_64", not(target_os = "android"))))]
impl Hush {
    pub fn is_quick() -> bool {
        false
    }

    pub fn new() -> Option<Self> {
        None
    }

    pub fn quieten(&mut self, _: &mut [f32; BLOCK]) {
        match *self {}
    }
}
