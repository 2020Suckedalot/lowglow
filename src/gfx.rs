//! Tiny OpenGL renderer: one background pass and one instanced batch for everything else.
use ab_glyph::{Font, FontRef, GlyphId, point};
use glow::HasContext;
use std::collections::HashMap;

const ATLAS: i32 = 1024;
const ATLAS_H: i32 = 1536;
/// Small covers live in one texture of fixed size, so a long library costs no more than a short one.
pub const TILE: i32 = 160;
const TILES: (i32, i32) = (10, 6);
const EMOJI: i32 = 512;
/// Horizontal positions a small glyph is drawn at within a pixel; whole pixels only would space letters unevenly.
const STEPS: f32 = 3.0;
/// Bigger display text is rasterised at this size and scaled, so the atlas stays 1 MB even at 4K.
const MAX_PX: f32 = 96.0;
pub const BANDS: usize = 32;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn has(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }
    pub fn pad(&self, d: f32) -> Rect {
        rect(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }
}

pub type Color = [f32; 4];
/// Large type looks best set a little tighter.
fn tracking(size: f32) -> f32 {
    -0.022 * ((size - 15.0) / 15.0).clamp(0.0, 1.0)
}

pub fn white(a: f32) -> Color {
    [1.0, 1.0, 1.0, a]
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    Text,
    Bold,
    Icon,
}

#[derive(Clone, Copy)]
struct Glyph {
    uv: [f32; 4],
    off: [f32; 2],
    size: [f32; 2],
    adv: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Quad {
    rect: [f32; 4],
    uv: [f32; 4],
    color: [f32; 4],
    /// radius, edge highlight, softness, mode
    p: [f32; 4],
    clip: [f32; 4],
}

pub struct Scene {
    pub mode: i32,
    pub time: f32,
    pub bass: f32,
    pub palette: [[f32; 3]; 3],
    pub bands: [f32; BANDS],
    pub center: (f32, f32),
    pub radius: f32,
}

pub struct Gfx {
    gl: glow::Context,
    quad: glow::Program,
    /// Background shader for one scene only; the others are not kept in memory.
    bg: Option<(i32, glow::Program)>,
    copy: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    atlas: glow::Texture,
    cover: glow::Texture,
    pub has_cover: bool,
    fbo: glow::Framebuffer,
    fbo_tex: glow::Texture,
    fbo_size: (i32, i32),
    quads: Vec<Quad>,
    glyphs: HashMap<(Face, char, u16, u8), Glyph>,
    tile_tex: Option<glow::Texture>,
    /// Picture name to (slot, frame it was last drawn in).
    tiles: HashMap<String, (i32, u64)>,
    frame: u64,
    /// Pictures drawn this frame that are not loaded.
    pub missing: Vec<String>,
    emoji_font: FontRef<'static>,
    emoji_tex: Option<glow::Texture>,
    emoji: HashMap<(u16, u16), Option<[f32; 4]>>,
    emoji_shelf: (i32, i32, i32),
    shelf: (i32, i32, i32),
    full: bool,
    rebuilt: bool,
    fonts: [FontRef<'static>; 3],
    fallback: Option<Vec<FontRef<'static>>>,
    clip: [f32; 4],
    /// Physical pixels per logical unit.
    pub scale: f32,
    pub size: (i32, i32),
    pub fade: f32,
}

const VS: &str = "#version 330 core
layout(location=0) in vec4 a_rect; layout(location=1) in vec4 a_uv; layout(location=2) in vec4 a_col;
layout(location=3) in vec4 a_p; layout(location=4) in vec4 a_clip;
uniform vec2 u_res; out vec2 v_pos; out vec2 v_uv; flat out vec4 v_rect, v_uvr, v_col, v_p, v_clip;
void main(){ vec2 c=vec2(gl_VertexID&1,gl_VertexID>>1); v_pos=a_rect.xy+c*a_rect.zw; v_uv=mix(a_uv.xy,a_uv.zw,c);
v_rect=a_rect; v_uvr=a_uv; v_col=a_col; v_p=a_p; v_clip=a_clip;
gl_Position=vec4(v_pos/u_res*vec2(2,-2)+vec2(-1,1),0,1); }";

const FS: &str = "#version 330 core
in vec2 v_pos; in vec2 v_uv; flat in vec4 v_rect, v_uvr, v_col, v_p, v_clip; out vec4 o;
uniform sampler2D u_atlas, u_cover, u_tiles, u_emoji;
// Corners flow into the sides instead of being plain arcs, except on capsules and circles.
float box(vec2 p, vec2 h, float r){ vec2 q=abs(p)-h+r; float n=mix(2.5,2.,smoothstep(.55,.9,r/min(h.x,h.y))); vec2 m=max(q,0.);
 float l=(m.x>0.&&m.y>0.)?pow(pow(m.x,n)+pow(m.y,n),1./n):max(m.x,m.y); return min(max(q.x,q.y),0.)+l-r; }
void main(){
 if(any(lessThan(v_pos,v_clip.xy))||any(greaterThan(v_pos,v_clip.zw))) discard;
 int m=int(v_p.w+.5); if(m==7){ o=texture(u_emoji,v_uv)*v_col.a; return; }
 vec2 c=v_pos-v_rect.xy-v_rect.zw*.5; vec4 col=v_col; float a=1.;
 if(m==1) a=texture(u_atlas,v_uv).r;
 else if(m==3){ a=0.; float w=0.; vec2 t=1./vec2(textureSize(u_atlas,0));
  for(int y=-4;y<=4;y++) for(int x=-4;x<=4;x++){ vec2 d=vec2(x,y); float g=exp(-dot(d,d)/9.); vec2 q=v_uv+d*t*v_p.z;
   if(all(greaterThan(q,v_uvr.xy))&&all(lessThan(q,v_uvr.zw))) a+=texture(u_atlas,q).r*g; w+=g; } a/=w; }
 else if(m==4){ vec2 h=v_rect.zw*.5; vec2 q=vec2(c.x,abs(c.y)); vec2 n=normalize(vec2(h.y,2.*h.x));
  float d=max(dot(q-vec2(h.x,0),n),-h.x-c.x)+v_p.x; a=clamp(.5-(d-v_p.x*.6),0.,1.); }
 else if(m==5){ float R=v_rect.z*.5, r=length(c)/R; float s=sin(v_p.y), k=cos(v_p.y); vec2 q=mat2(k,s,-s,k)*c/R;
  float e=1.5/R; a=1.-smoothstep(1.-e,1.,r); a*=smoothstep(.035,.035+e,r); vec3 v=vec3(.035)+.03*sin(r*260.)*step(.5,r);
  float sh=pow(abs(cos(atan(c.y,c.x)*1.+.6)),14.); v+=sh*.16*step(.47,r); vec3 art=texture(u_cover,q/.92+.5).rgb;
  col.rgb*=mix(art,v,smoothstep(.46-e,.46,r)); }
 else { vec2 h=v_rect.zw*.5-v_p.z; float d=box(c,h,min(v_p.x,min(h.x,h.y)));
  a=v_p.z>0.?1.-smoothstep(-v_p.z,v_p.z,d):clamp(.5-d,0.,1.);
  if(m==2) col*=texture(u_cover,v_uv); if(m==6) col.rgb*=texture(u_tiles,v_uv).rgb;
  if(v_p.y>0.){ float e=clamp(1.5-abs(d+1.),0.,1.); float lit=.45-.55*c.y/v_rect.w+.15*c.x/v_rect.z; float k=e*v_p.y*max(lit,.12);
   float na=col.a+k*(1.-col.a); col=vec4(mix(col.rgb,vec3(1),k/max(na,.001)),na); } }
 o=vec4(col.rgb,1.)*(col.a*a); }";

const FULL: &str = "#version 330 core
out vec2 uv; void main(){ uv=vec2((gl_VertexID<<1)&2,gl_VertexID&2); gl_Position=vec4(uv*2.-1.,0,1); }";

const BG: &str = "
in vec2 uv; out vec4 o; uniform vec2 u_res; uniform float t, bass, rad; uniform vec3 pal[3]; uniform float band[32]; uniform vec2 ctr; uniform sampler2D u_cover;
float h(vec2 p){ p=fract(p*vec2(123.34,456.21)); p+=dot(p,p+45.32); return fract(p.x*p.y); }
float n(vec2 p){ vec2 i=floor(p),f=fract(p); f=f*f*(3.-2.*f); return mix(mix(h(i),h(i+vec2(1,0)),f.x),mix(h(i+vec2(0,1)),h(i+vec2(1,1)),f.x),f.y); }
float sp(float x){ x=clamp(x,0.,1.)*31.; int i=int(x); return mix(band[i],band[min(i+1,31)],smoothstep(0.,1.,fract(x))); }
vec3 aurora(vec2 p){
 float asp=u_res.x/u_res.y; vec3 c=mix(pal[1]*.20,pal[0]*.13,p.y+.25*n(vec2(p.x*1.5,t*.03)))+.012;
 for(int i=0;i<3;i++){ float f=float(i); float x=p.x*asp;
  float w=n(vec2(x*.9+f*7.3+t*.035,t*.05+f*3.))+.5*n(vec2(x*2.3-t*.06,f*5.+t*.04));
  float y=.10+.16*f+.42*w; float d=p.y-y; float g=d>0.?exp(-d*3.2):exp(d*13.);
  float ray=.45+.55*n(vec2(x*9.+w*5.+f*11.,t*.16+f))*(.6+.4*n(vec2(x*31.,t*.3)));
  c+=pal[i]*g*ray*(.30+.24*bass); }
 return c; }
vec3 cov(vec2 p,float zoom,float lod){ float asp=u_res.x/u_res.y; p=(p-.5)*zoom; if(asp>1.) p.y/=asp; else p.x*=asp; p+=.5; return textureLod(u_cover,vec2(p.x,1.-p.y),lod).rgb; }
vec3 blur(vec2 p,float zoom){ vec3 s=vec3(0); for(int i=0;i<12;i++){ float a=float(i)*2.4, r=.028*sqrt(float(i)); s+=cov(p+r*vec2(cos(a),sin(a)),zoom,5.); } return s/12.; }
void main(){ vec2 p=uv; vec2 q=(gl_FragCoord.xy-ctr)/u_res.y; vec3 c;

#if mode>=3
 { float asp=u_res.x/u_res.y;

#if mode==3
 { c=mix(pal[1]*.05,pal[0]*.10,p.y); for(int i=0;i<6;i++){ float f=float(i); vec2 o1=vec2(asp*(.08+.168*f),1.08); vec2 d=vec2(p.x*asp,p.y)-o1;
    float a=atan(d.x,-d.y)-.55*sin(t*(.32+.05*f)+f*1.9); float w=.055+.05*sp(f/7.); float b=exp(-a*a/(w*w))*exp(-length(d)*.9); c+=pal[i%3]*b*(.35+1.1*sp(f/7.)); }
   c+=pal[2]*.16*exp(-p.y*7.)*(.5+bass); }

#elif mode==4
 { c=mix(pal[1]*.10,pal[0]*.05,length(q))+pal[1]*.35*exp(-length(q)*3.5)*(.5+.6*bass);
   for(int i=0;i<4;i++){ float f=float(i); float z=fract(t*.16+f*.25); vec2 g=q*(1.-z)*16.+f*13.7; vec2 id=floor(g); vec2 at=vec2(h(id+f),h(id+f+9.1))*.7+.15; vec2 d=fract(g)-at;
    vec2 dir=normalize(q+1e-4); float al=dot(d,dir), ac=dot(d,vec2(-dir.y,dir.x)); float len=.05+.30*z*(.5+bass);
    float s=smoothstep(.045,.0,abs(ac))*smoothstep(len,.0,abs(al)); c+=mix(vec3(1),pal[int(h(id)*2.99)],.55)*s*step(.55,h(id+3.3))*z*(1.-smoothstep(.85,1.,z))*1.3; } }

#elif mode==5
 { c=pal[1]*.12; for(int i=0;i<5;i++){ float f=float(i); vec2 o1=vec2(asp*(.5+.42*sin(t*.07*(1.+f*.3)+f*2.1)),.5+.38*cos(t*.06*(1.+f*.2)+f*1.3)); float d=length(vec2(p.x*asp,p.y)-o1); c+=pal[i%3]*.42*exp(-d*d*(5.5-1.6*bass)); } }

#elif mode==6
 { float z=.80+.12*sin(t*.05); c=cov(p+vec2(.05*sin(t*.041),.05*cos(t*.033)),z,0.); c*=.35+.65*smoothstep(1.05,.25,length((p-.5)*vec2(1.1,1.)));
   c*=mix(.25,1.,smoothstep(.02,.45,p.y)); c+=(h(gl_FragCoord.xy*.37+fract(t)*91.)-.5)*.045; }

#else
 { c=blur(p,.8+.06*sin(t*.08)); c=mix(vec3(dot(c,vec3(.3,.55,.15))),c,1.25)*(.40+.12*bass); }
#endif
 }

#elif mode==2
 { float r=length(q)+1e-3; float a=atan(q.y,q.x)/6.28318; float z=.28/r+t*.35; float e=sp(fract(z*.12));
  float ring=smoothstep(.5,.0,abs(fract(z*2.)-.5)*1.6); float k=fract(a*3.+.05*sin(z)+t*.01)*3.; int i=int(k);
  vec3 hue=mix(pal[i],pal[(i+1)%3],smoothstep(.2,.8,fract(k)));
  float slat=smoothstep(.30,.36,abs(fract(a*24.+floor(z*2.)*.5)-.5));
  c=hue*(ring*(.15+.9*e)*(.35+.65*slat)+.05)*smoothstep(.02,.7,r)*1.4+pal[2]*exp(-r*7.)*(.35+.5*bass); }

#else
 { c=aurora(p);
#if mode==1
 { c*=.55; float r=length(q); float a=atan(q.x,q.y)/3.14159; float R=rad/u_res.y;
  float v=sp(abs(a)*.92); float bars=smoothstep(.22,.32,.5-abs(fract(a*48.)-.5)); float top=R*1.16+v*R*.62;
  vec3 hue=mix(pal[0],pal[2],.5+.5*sin(a*3.14159+t*.4)); float px=1.5/u_res.y;
  c+=hue*1.3*bars*smoothstep(R*1.12-px,R*1.12+px,r)*(1.-smoothstep(top-px,top+px,r));
  c+=hue*(.22+.4*bass)*exp(-abs(r-R*1.08)*16.); }
#endif
 }
#endif
 c=c/(1.+.35*c); o=vec4(c,1); }";

const COPY: &str = "#version 330 core
in vec2 uv; out vec4 o; uniform sampler2D u_tex; uniform float t, sc; uniform int stars;
float h(vec2 p){ p=fract(p*vec2(123.34,456.21)); p+=dot(p,p+45.32); return fract(p.x*p.y); }
void main(){ vec3 c=texture(u_tex,uv).rgb; vec2 q=gl_FragCoord.xy/sc/46.; vec2 g=floor(q); float k=h(g);
 if(stars==1&&k>.80){ vec2 at=.15+.7*vec2(h(g+7.1),h(g+3.7)); float d=length(q-g-at)*46.; c+=(.10+.32*h(g+1.3))*(.55+.45*sin(t*(.5+k)+k*90.))*smoothstep(1.3,.2,d); } float d=fract(52.9829189*fract(dot(gl_FragCoord.xy,vec2(.06711056,.00583715)))); o=vec4(c+(d-.5)/200.,1); }";

unsafe fn program(gl: &glow::Context, vs: &str, fs: &str) -> glow::Program {
    unsafe {
        let p = gl.create_program().expect("program");
        for (k, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
            let s = gl.create_shader(k).expect("shader");
            gl.shader_source(s, src);
            gl.compile_shader(s);
            assert!(gl.get_shader_compile_status(s), "{}", gl.get_shader_info_log(s));
            gl.attach_shader(p, s);
            gl.delete_shader(s);
        }
        gl.link_program(p);
        assert!(gl.get_program_link_status(p), "{}", gl.get_program_info_log(p));
        p
    }
}

unsafe fn texture(gl: &glow::Context, min: u32) -> glow::Texture {
    unsafe {
        let t = gl.create_texture().expect("texture");
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        for (k, v) in [
            (glow::TEXTURE_MIN_FILTER, min),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        }
        t
    }
}

/// System fonts for scripts Inter lacks. Memory-mapped, and only when such text first appears.
fn system_fonts() -> Vec<FontRef<'static>> {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut paths: Vec<String> = ["YuGothM.ttc", "msyh.ttc", "malgun.ttf", "segoeui.ttf", "seguisym.ttf", "LeelawUI.ttf", "Nirmala.ttf", "Nirmala.ttc"]
        .iter()
        .map(|f| format!("{windir}\\Fonts\\{f}"))
        .collect();
    paths.extend(
        [
            "/System/Library/Fonts/ヒラギノ角ゴシック W4.ttc",
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ]
        .map(String::from),
    );
    paths
        .iter()
        .filter_map(|p| {
            let f = std::fs::File::open(p).ok()?;
            let m: &'static memmap2::Mmap = Box::leak(Box::new(unsafe { memmap2::Mmap::map(&f) }.ok()?));
            FontRef::try_from_slice_and_index(m, 0).ok()
        })
        .collect()
}

const EMOJI_FONT: &[u8] = include_bytes!("../assets/emoji.ttf");
const EMOJI_ADVANCE: f32 = 1.26;

/// Half the size in each direction, for the next mip level.
fn halve(px: &[u8], n: usize) -> Vec<u8> {
    let at = |x: usize, y: usize, c: usize| px[(y * n + x) * 4 + c] as u32;
    let mut out = Vec::with_capacity(n * n);
    for y in (0..n - 1).step_by(2) {
        for x in (0..n - 1).step_by(2) {
            out.extend((0..4).map(|c| ((at(x, y, c) + at(x + 1, y, c) + at(x, y + 1, c) + at(x + 1, y + 1, c) + 2) / 4) as u8));
        }
    }
    out
}

/// The emoji `t` begins with, as a glyph and its length in bytes, joining flags, families and skin tones.
fn emoji_at(font: &FontRef<'static>, t: &str) -> Option<(u16, usize)> {
    let mut it = t.char_indices().peekable();
    let (_, c) = it.next()?;
    let styled = |c: char| c == '\u{fe0f}' || c == '\u{20e3}';
    let alone = matches!(c as u32, 0x1f000.. | 0x2300..=0x23ff | 0x2600..=0x27bf | 0x2b00..=0x2bff);
    if !alone && !it.peek().is_some_and(|n| styled(n.1)) {
        return None;
    }
    let first = font.glyph_id(c).0;
    if first == 0 {
        return None;
    }
    // The longest run that could belong together, ignoring the "show as emoji" marks.
    let mut run: Vec<(u16, usize)> = vec![];
    let mut end = c.len_utf8();
    for (i, c) in it {
        if c == '\u{fe0f}' {
            match run.last_mut() {
                Some(l) => l.1 = i + 3,
                None => end = i + 3,
            }
            continue;
        }
        let id = font.glyph_id(c).0;
        if id == 0 || run.len() >= 9 {
            break;
        }
        run.push((id, i + c.len_utf8()));
    }
    let mark = font.glyph_id('\u{fe0f}').0;
    let found = (|| {
        use ttf_parser::gsub::SubstitutionSubtable;
        let face = ttf_parser::Face::parse(EMOJI_FONT, 0).ok()?;
        let l = face.tables().gsub?.lookups.get(0)?;
        let SubstitutionSubtable::Ligature(l) = l.subtables.get::<SubstitutionSubtable>(0)? else { return None };
        let set = l.ligature_sets.get(l.coverage.get(ttf_parser::GlyphId(first))?)?;
        let mut best = None;
        for lig in set {
            let parts: Vec<u16> = lig.components.into_iter().map(|g| g.0).filter(|g| *g != mark || mark == 0).collect();
            let n = parts.len();
            if n > 0 && n <= run.len() && best.is_none_or(|(m, _)| n > m) && parts.iter().zip(&run).all(|(a, b)| *a == b.0) {
                best = Some((n, lig.glyph.0));
            }
        }
        best
    })();
    match found {
        Some((n, id)) => Some((id, run[n - 1].1)),
        None if alone || t[c.len_utf8()..].starts_with('\u{fe0f}') && !c.is_ascii() => Some((first, end)),
        None => None,
    }
}

/// `n` by `n` premultiplied RGBA pixels of a layered colour glyph.
fn emoji_pixels(font: &FontRef<'static>, id: u16, n: usize) -> Option<Vec<u8>> {
    use ttf_parser::{GlyphId as Id, RgbaColor, Transform, colr};
    #[derive(Default)]
    struct Layers(Vec<(u16, [f32; 4])>, u16);
    impl<'a> colr::Painter<'a> for Layers {
        fn outline_glyph(&mut self, g: Id) {
            self.1 = g.0;
        }
        fn paint(&mut self, p: colr::Paint<'a>) {
            if let colr::Paint::Solid(c) = p {
                self.0.push((self.1, [c.red, c.green, c.blue, c.alpha].map(|v| v as f32 / 255.0)));
            }
        }
        fn push_clip(&mut self) {}
        fn push_clip_box(&mut self, _: colr::ClipBox) {}
        fn pop_clip(&mut self) {}
        fn push_layer(&mut self, _: colr::CompositeMode) {}
        fn pop_layer(&mut self) {}
        fn push_transform(&mut self, _: Transform) {}
        fn pop_transform(&mut self) {}
    }
    let face = ttf_parser::Face::parse(EMOJI_FONT, 0).ok()?;
    let mut l = Layers::default();
    face.tables().colr?.paint(Id(id), 0, &mut l, &[], RgbaColor::new(255, 255, 255, 255))?;
    let em = font.units_per_em()?;
    // Fit the full drawing area, which in this font runs from the descent to the ascent.
    let (top, tall) = (font.ascent_unscaled(), font.height_unscaled().max(em));
    let k = n as f32 / tall;
    let left = (n as f32 - font.h_advance_unscaled(GlyphId(id)) * k) / 2.0;
    let mut out = vec![0f32; n * n * 4];
    for (g, c) in l.0 {
        let Some(o) = font.outline_glyph(GlyphId(g).with_scale_and_position(n as f32 * font.height_unscaled() / tall, point(left, top * k))) else { continue };
        let b = o.px_bounds();
        o.draw(|x, y, v| {
            let (x, y) = (x as i32 + b.min.x as i32, y as i32 + b.min.y as i32);
            if x < 0 || y < 0 || x >= n as i32 || y >= n as i32 {
                return;
            }
            let p = &mut out[(y as usize * n + x as usize) * 4..][..4];
            let a = v.min(1.0) * c[3];
            for i in 0..3 {
                p[i] = p[i] * (1.0 - a) + c[i] * a;
            }
            p[3] = p[3] * (1.0 - a) + a;
        });
    }
    Some(out.into_iter().map(|v| (v * 255.0 + 0.5) as u8).collect())
}

impl Gfx {
    pub fn new(gl: glow::Context) -> Self {
        let font = |b: &'static [u8]| FontRef::try_from_slice(b).expect("bundled font");
        unsafe {
            let quad = program(&gl, VS, FS);
            let copy = program(&gl, FULL, COPY);
            let vao = gl.create_vertex_array().expect("vao");
            let vbo = gl.create_buffer().expect("vbo");
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            for i in 0..5 {
                gl.enable_vertex_attrib_array(i);
                gl.vertex_attrib_pointer_f32(i, 4, glow::FLOAT, false, size_of::<Quad>() as i32, i as i32 * 16);
                gl.vertex_attrib_divisor(i, 1);
            }
            let atlas = texture(&gl, glow::LINEAR);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            let zero = vec![0u8; (ATLAS * ATLAS_H) as usize];
            let px = glow::PixelUnpackData::Slice(Some(&zero));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R8 as i32, ATLAS, ATLAS_H, 0, glow::RED, glow::UNSIGNED_BYTE, px);
            let cover = texture(&gl, glow::LINEAR_MIPMAP_LINEAR);
            let fbo_tex = texture(&gl, glow::LINEAR);
            let fbo = gl.create_framebuffer().expect("fbo");
            gl.use_program(Some(quad));
            for (i, n) in ["u_cover", "u_tiles", "u_emoji"].iter().enumerate() {
                gl.uniform_1_i32(gl.get_uniform_location(quad, n).as_ref(), i as i32 + 1);
            }
            Gfx {
                gl, quad, copy,
                bg: None, vao, vbo, atlas, cover, fbo, fbo_tex,
                has_cover: false,
                fbo_size: (0, 0),
                quads: Vec::with_capacity(1024),
                glyphs: HashMap::new(),
                tile_tex: None,
                tiles: HashMap::new(),
                frame: 0,
                missing: vec![],
                emoji_font: font(EMOJI_FONT),
                emoji_tex: None,
                emoji: HashMap::new(),
                emoji_shelf: (1, 1, 0),
                shelf: (1, 1, 0),
                full: false,
                rebuilt: false,
                fonts: [
                    font(include_bytes!("../assets/text.ttf")),
                    font(include_bytes!("../assets/bold.ttf")),
                    font(include_bytes!("../assets/icons.ttf")),
                ],
                fallback: None,
                clip: [0.0, 0.0, 1e6, 1e6],
                scale: 1.0,
                size: (1, 1),
                fade: 1.0,
            }
        }
    }

    pub fn set_cover(&mut self, w: u32, h: u32, rgba: &[u8]) {
        self.has_cover = w > 0;
        if w == 0 {
            return;
        }
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.cover));
            let px = glow::PixelUnpackData::Slice(Some(rgba));
            self.gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, px);
            self.gl.generate_mipmap(glow::TEXTURE_2D);
        }
    }

    pub fn clip(&mut self, r: Option<Rect>) {
        let s = self.scale;
        self.clip = r.map_or([0.0, 0.0, 1e6, 1e6], |r| [r.x * s, r.y * s, (r.x + r.w) * s, (r.y + r.h) * s]);
    }

    fn push(&mut self, r: Rect, uv: [f32; 4], mut color: Color, p: [f32; 4]) {
        color[3] *= self.fade;
        if color[3] <= 0.002 {
            return;
        }
        let s = self.scale;
        self.quads.push(Quad {
            rect: [r.x * s, r.y * s, r.w * s, r.h * s],
            uv,
            color,
            p: [p[0] * s, p[1], p[2] * s, p[3]],
            clip: self.clip,
        });
    }

    pub fn fill(&mut self, r: Rect, radius: f32, c: Color) {
        self.push(r, [0.0; 4], c, [radius, 0.0, 0.0, 0.0]);
    }

    /// Translucent panel with a lit top edge.
    pub fn glass(&mut self, r: Rect, radius: f32, c: Color, edge: f32) {
        // Hairlines, not outlines.
        self.push(r, [0.0; 4], c, [radius, edge * 0.5, 0.0, 0.0]);
    }

    pub fn shadow(&mut self, r: Rect, radius: f32, soft: f32, c: Color) {
        self.push(r.pad(soft), [0.0; 4], c, [radius, 0.0, soft, 0.0]);
    }

    pub fn play_mark(&mut self, r: Rect, c: Color) {
        self.push(r, [0.0; 4], c, [1.5, 0.0, 0.0, 4.0]);
    }

    /// The cover, cropped to fill `r`.
    pub fn cover(&mut self, r: Rect, radius: f32, a: f32) {
        if !self.has_cover {
            return self.glass(r, radius, white(0.08 * a), 0.3 * a);
        }
        let k = (r.w / r.h).min(1.0) / 2.0;
        let m = (r.h / r.w).min(1.0) / 2.0;
        self.push(r, [0.5 - k, 0.5 - m, 0.5 + k, 0.5 + m], white(a), [radius, 0.35 * a, 0.0, 2.0]);
    }

    /// One tile of the cover: `(u, v)` is its corner and `k` its size, all 0..1.
    pub fn crop(&mut self, r: Rect, radius: f32, a: f32, (u, v): (f32, f32), k: f32) {
        if self.has_cover {
            self.push(r, [u, v, u + k, v + k], white(a), [radius, 0.25 * a, 0.0, 2.0]);
        } else {
            self.glass(r, radius, white(0.08 * a), 0.2 * a);
        }
    }

    /// A small picture by name. False, with a plain placeholder drawn, until it has been loaded.
    pub fn tile(&mut self, id: &str, r: Rect, radius: f32, a: f32) -> bool {
        let Some(t) = self.tiles.get_mut(id) else {
            self.glass(r, radius, white(0.08 * a), 0.2 * a);
            if !id.is_empty() {
                self.missing.push(id.into());
            }
            return false;
        };
        t.1 = self.frame;
        let (x, y) = ((t.0 % TILES.0) as f32, (t.0 / TILES.0) as f32);
        // Stay clear of the neighbours at the smallest mip level.
        let e = 2.0 / TILE as f32;
        let (w, h) = (TILES.0 as f32, TILES.1 as f32);
        self.push(r, [(x + e) / w, (y + e) / h, (x + 1.0 - e) / w, (y + 1.0 - e) / h], white(a), [radius, 0.22 * a, 0.0, 6.0]);
        true
    }

    /// Store a loaded picture (`TILE` square, RGBA), replacing the one unused for longest.
    pub fn add_tile(&mut self, id: String, rgba: Vec<u8>) {
        if rgba.len() != (TILE * TILE * 4) as usize {
            return;
        }
        let n = TILES.0 * TILES.1;
        let slot = match self.tiles.get(&id) {
            Some(t) => t.0,
            None if (self.tiles.len() as i32) < n => self.tiles.len() as i32,
            None => {
                let Some((k, t)) = self.tiles.iter().min_by_key(|t| t.1.1).map(|(k, t)| (k.clone(), *t)) else { return };
                if t.1 + 1 >= self.frame {
                    return; // everything stored is on screen right now
                }
                self.tiles.remove(&k);
                t.0
            }
        };
        let gl = &self.gl;
        unsafe {
            gl.active_texture(glow::TEXTURE2);
            let tex = *self.tile_tex.get_or_insert_with(|| {
                let t = texture(gl, glow::LINEAR_MIPMAP_LINEAR);
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, 2);
                for l in 0..3 {
                    let (w, h) = ((TILES.0 * TILE) >> l, (TILES.1 * TILE) >> l);
                    gl.tex_image_2d(glow::TEXTURE_2D, l, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                }
                t
            });
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            let mut px = rgba;
            for l in 0..3 {
                let s = TILE >> l;
                let data = glow::PixelUnpackData::Slice(Some(&px));
                gl.tex_sub_image_2d(glow::TEXTURE_2D, l, slot % TILES.0 * s, slot / TILES.0 * s, s, s, glow::RGBA, glow::UNSIGNED_BYTE, data);
                px = halve(&px, s as usize);
            }
            gl.active_texture(glow::TEXTURE0);
        }
        self.tiles.insert(id, (slot, self.frame));
    }

    /// An emoji glyph in colour, rasterised at `px`; None if it cannot be drawn.
    fn emoji_uv(&mut self, id: u16, px: f32) -> Option<[f32; 4]> {
        let key = (id, px.round() as u16);
        if let Some(e) = self.emoji.get(&key) {
            return *e;
        }
        let n = key.1.clamp(4, 200) as i32;
        let (mut x, mut y, mut row) = self.emoji_shelf;
        if x + n + 1 > EMOJI {
            (x, y, row) = (1, y + row + 1, 0);
        }
        if y + n + 1 > EMOJI {
            self.full = true;
            return None;
        }
        let uv = emoji_pixels(&self.emoji_font, id, n as usize).map(|px| {
            let gl = &self.gl;
            unsafe {
                gl.active_texture(glow::TEXTURE3);
                let tex = *self.emoji_tex.get_or_insert_with(|| {
                    let t = texture(gl, glow::LINEAR);
                    let zero = vec![0u8; (EMOJI * EMOJI * 4) as usize];
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, EMOJI, EMOJI, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&zero)));
                    t
                });
                gl.bind_texture(glow::TEXTURE_2D, Some(tex));
                gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, x, y, n, n, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&px)));
                gl.active_texture(glow::TEXTURE0);
            }
            self.emoji_shelf = (x + n + 1, y, row.max(n));
            let a = EMOJI as f32;
            [x as f32 / a, y as f32 / a, (x + n) as f32 / a, (y + n) as f32 / a]
        });
        self.emoji.insert(key, uv);
        uv
    }

    pub fn disc(&mut self, r: Rect, angle: f32) {
        self.push(r, [0.0; 4], white(1.0), [0.0, angle, 0.0, 5.0]);
    }

    fn font_for(&mut self, face: Face, c: char) -> (FontRef<'static>, GlyphId) {
        let f = &self.fonts[face as usize];
        let id = f.glyph_id(c);
        if id.0 != 0 || c.is_whitespace() || c.is_control() {
            return (f.clone(), id);
        }
        for f in self.fallback.get_or_insert_with(system_fonts) {
            let id = f.glyph_id(c);
            if id.0 != 0 {
                return (f.clone(), id);
            }
        }
        (self.fonts[face as usize].clone(), id)
    }

    /// `step` is the glyph's position within a pixel, in `STEPS`ths.
    fn glyph(&mut self, face: Face, c: char, px: f32, step: u8) -> Glyph {
        let key = (face, c, (px * 4.0) as u16, step);
        if let Some(g) = self.glyphs.get(&key) {
            return *g;
        }
        let (font, id) = self.font_for(face, c);
        let em = font.units_per_em().unwrap_or(1000.0);
        let adv = font.h_advance_unscaled(id) * px / em;
        let mut g = Glyph { uv: [0.0; 4], off: [0.0; 2], size: [0.0; 2], adv };
        let scaled = id.with_scale_and_position(px * font.height_unscaled() / em, point(step as f32 / STEPS, 0.0));
        if let Some(o) = font.outline_glyph(scaled) {
            let b = o.px_bounds();
            // Room around big glyphs for the lyric glow.
            let pad = if px > 28.0 { (px * 0.28) as i32 } else { 1 };
            let (w, h) = (b.width().ceil() as i32 + 2 * pad, b.height().ceil() as i32 + 2 * pad);
            let (mut x, mut y, mut row) = self.shelf;
            if x + w + 1 > ATLAS {
                (x, y, row) = (1, y + row + 1, 0);
            }
            if y + h + 1 > ATLAS_H || w + 2 > ATLAS {
                self.full = true;
                return g;
            }
            let mut buf = vec![0u8; (w * h) as usize];
            o.draw(|gx, gy, v| {
                if let Some(p) = buf.get_mut(((gy as i32 + pad) * w + gx as i32 + pad) as usize) {
                    *p = (v.min(1.0) * 255.0) as u8;
                }
            });
            unsafe {
                self.gl.active_texture(glow::TEXTURE0);
                self.gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
                let data = glow::PixelUnpackData::Slice(Some(&buf));
                self.gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, x, y, w, h, glow::RED, glow::UNSIGNED_BYTE, data);
            }
            self.shelf = (x + w + 1, y, row.max(h));
            let (a, b2) = (ATLAS as f32, ATLAS_H as f32);
            g.uv = [x as f32 / a, y as f32 / b2, (x + w) as f32 / a, (y + h) as f32 / b2];
            g.off = [b.min.x - pad as f32, b.min.y - pad as f32];
            g.size = [w as f32, h as f32];
        }
        self.glyphs.insert(key, g);
        g
    }

    fn px(&self, size: f32) -> f32 {
        (size * self.scale * 2.0).round() / 2.0
    }

    /// What to draw next in `t`: an emoji glyph or one character, and how many bytes it takes up.
    fn next(&self, t: &str) -> (Result<char, u16>, usize) {
        let c = t.chars().next().unwrap_or(' ');
        match emoji_at(&self.emoji_font, t) {
            Some((id, n)) => (Err(id), n),
            None => (Ok(c), c.len_utf8()),
        }
    }

    /// Space between two neighbours beyond their own widths, in pixels at `px`.
    fn kern(&self, face: Face, a: char, b: char, px: f32) -> f32 {
        let f = &self.fonts[face as usize];
        let k = f.kern_unscaled(f.glyph_id(a), f.glyph_id(b));
        k * px / f.units_per_em().unwrap_or(1000.0)
    }

    pub fn width(&mut self, face: Face, size: f32, t: &str) -> f32 {
        let full = self.px(size);
        let px = full.min(MAX_PX);
        let tight = px * tracking(size);
        let (mut w, mut rest, mut last) = (0.0, t, None);
        while !rest.is_empty() {
            let (g, n) = self.next(rest);
            match g {
                Err(_) => (w, last) = (w + px * EMOJI_ADVANCE, None),
                Ok(c) => {
                    w += last.map_or(0.0, |l| self.kern(face, l, c, px) + tight) + self.glyph(face, c, px, 0).adv;
                    last = Some(c);
                }
            }
            rest = &rest[n..];
        }
        w * full / px / self.scale
    }

    /// Draws at a baseline; returns the end x.
    pub fn text(&mut self, face: Face, size: f32, x: f32, y: f32, c: Color, t: &str) -> f32 {
        let (px, s) = (self.px(size), self.scale);
        let tight = px * tracking(size);
        let (mut pen, base) = (x * s, (y * s).round());
        let (mut rest, mut last) = (t, None);
        while !rest.is_empty() {
            let (g, n) = self.next(rest);
            rest = &rest[n..];
            match g {
                Err(id) => {
                    let e = (px * 1.18).round();
                    if let Some(uv) = self.emoji_uv(id, e) {
                        let r = rect((pen + px * 0.04).round() / s, (base - (px * 0.97).round()) / s, e / s, e / s);
                        self.push(r, uv, white(c[3].max(0.8)), [0.0, 0.0, 0.0, 7.0]);
                    }
                    pen += px * EMOJI_ADVANCE;
                    last = None;
                }
                Ok(ch) => {
                    pen += last.map_or(0.0, |l| self.kern(face, l, ch, px) + tight);
                    // Large glyphs are far wider than the error of whole pixels.
                    let sub = if px <= 30.0 { STEPS } else { 1.0 };
                    let at = (pen * sub).round() / sub;
                    let step = ((at - at.floor()) * STEPS).round() as u8 % STEPS as u8;
                    let g = self.glyph(face, ch, px, step);
                    if g.size[0] > 0.0 {
                        let r = rect((at.floor() + g.off[0]) / s, (base + g.off[1]) / s, g.size[0] / s, g.size[1] / s);
                        self.push(r, g.uv, c, [0.0, 0.0, 0.0, 1.0]);
                    }
                    pen += g.adv;
                    last = Some(ch);
                }
            }
        }
        pen / s
    }

    /// Like `text`, but shortened with an ellipsis to fit `max`.
    pub fn fit(&mut self, face: Face, size: f32, x: f32, y: f32, max: f32, c: Color, t: &str) -> f32 {
        if self.width(face, size, t) <= max {
            return self.text(face, size, x, y, c, t);
        }
        let room = max - self.width(face, size, "…");
        let (mut w, mut end) = (0.0, 0);
        while end < t.len() {
            let (_, n) = self.next(&t[end..]);
            w += self.width(face, size, &t[end..end + n]);
            if w > room {
                break;
            }
            end += n;
        }
        self.text(face, size, x, y, c, &format!("{}…", t[..end].trim_end()))
    }

    /// One lyric character: subpixel placed, scalable, optionally glowing. Returns its advance.
    pub fn lyric(&mut self, face: Face, size: f32, zoom: f32, x: f32, y: f32, c: Color, glow: Option<Color>, ch: char) -> f32 {
        let (full, s) = (self.px(size), self.scale);
        let px = full.min(MAX_PX);
        let zoom = zoom * full / px;
        let g = self.glyph(face, ch, px, 0);
        if g.size[0] > 0.0 {
            let k = zoom / s;
            let r = rect(x + g.off[0] * k, y + g.off[1] * k, g.size[0] * k, g.size[1] * k);
            if let Some(gc) = glow {
                self.push(r, g.uv, gc, [0.0, 0.0, px * 0.05 / s, 3.0]);
            }
            self.push(r, g.uv, c, [0.0, 0.0, 0.0, 1.0]);
        }
        (g.adv + px * tracking(size)) * zoom / s
    }

    pub fn icon(&mut self, code: char, size: f32, cx: f32, cy: f32, c: Color) {
        let (px, s) = (self.px(size), self.scale);
        let g = self.glyph(Face::Icon, code, px, 0);
        let (w, h) = (g.size[0] / s, g.size[1] / s);
        let r = rect(((cx - w / 2.0) * s).round() / s, ((cy - h / 2.0) * s).round() / s, w, h);
        self.push(r, g.uv, c, [0.0, 0.0, 0.0, 1.0]);
    }

    /// Returns false if the glyph atlas overflowed and the frame should be rebuilt.
    pub fn flush(&mut self, sc: &Scene) -> bool {
        // Rebuild once; if one frame alone overflows the atlas, draw it with gaps rather than spin.
        if std::mem::take(&mut self.full) && !std::mem::replace(&mut self.rebuilt, true) {
            self.glyphs.clear();
            self.emoji.clear();
            (self.shelf, self.emoji_shelf) = ((1, 1, 0), (1, 1, 0));
            self.quads.clear();
            return false;
        }
        self.rebuilt = false;
        let gl = &self.gl;
        let (w, h) = self.size;
        unsafe {
            // Aurora is all low frequencies: a quarter of the resolution looks the same.
            let div = if [0, 5, 7].contains(&sc.mode) { 4 } else { 1 };
            let fs = ((w / div).max(1), (h / div).max(1));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_vertex_array(Some(self.vao));
            gl.disable(glow::BLEND);
            if div > 1 {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
                if fs != self.fbo_size {
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.fbo_tex));
                    gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, fs.0, fs.1, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                    gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(self.fbo_tex), 0);
                    self.fbo_size = fs;
                }
            }
            gl.viewport(0, 0, fs.0, fs.1);
            let bg = match self.bg {
                Some((m, p)) if m == sc.mode => p,
                old => {
                    if let Some((_, p)) = old {
                        gl.delete_program(p);
                    }
                    let p = program(gl, FULL, &format!("#version 330 core\n#define mode {}\n{BG}", sc.mode));
                    self.bg = Some((sc.mode, p));
                    p
                }
            };
            gl.use_program(Some(bg));
            let u = |n: &str| gl.get_uniform_location(bg, n);
            gl.uniform_1_i32(u("u_cover").as_ref(), 1);
            gl.uniform_2_f32(u("u_res").as_ref(), fs.0 as f32, fs.1 as f32);
            gl.uniform_1_f32(u("t").as_ref(), sc.time);
            gl.uniform_1_f32(u("bass").as_ref(), sc.bass);
            gl.uniform_1_f32(u("rad").as_ref(), sc.radius * self.scale);
            gl.uniform_3_f32_slice(u("pal").as_ref(), sc.palette.as_flattened());
            gl.uniform_1_f32_slice(u("band").as_ref(), &sc.bands);
            gl.uniform_2_f32(u("ctr").as_ref(), sc.center.0 * self.scale, h as f32 - sc.center.1 * self.scale);
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.cover));
            gl.active_texture(glow::TEXTURE0);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            if div > 1 {
                gl.bind_framebuffer(glow::FRAMEBUFFER, None);
                gl.viewport(0, 0, w, h);
                gl.use_program(Some(self.copy));
                gl.uniform_1_f32(gl.get_uniform_location(self.copy, "t").as_ref(), sc.time);
                gl.uniform_1_i32(gl.get_uniform_location(self.copy, "stars").as_ref(), (sc.mode == 0) as i32);
                gl.uniform_1_f32(gl.get_uniform_location(self.copy, "sc").as_ref(), self.scale);
                gl.bind_texture(glow::TEXTURE_2D, Some(self.fbo_tex));
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.quad));
            gl.uniform_2_f32(gl.get_uniform_location(self.quad, "u_res").as_ref(), w as f32, h as f32);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas));
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.cover));
            gl.active_texture(glow::TEXTURE2);
            gl.bind_texture(glow::TEXTURE_2D, self.tile_tex);
            gl.active_texture(glow::TEXTURE3);
            gl.bind_texture(glow::TEXTURE_2D, self.emoji_tex);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            let bytes = std::slice::from_raw_parts(self.quads.as_ptr() as *const u8, size_of_val(&self.quads[..]));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
            gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, self.quads.len() as i32);
        }
        self.quads.clear();
        self.frame += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_are_found_and_joined() {
        let f = FontRef::try_from_slice(EMOJI_FONT).unwrap();
        let one = |t: &str| emoji_at(&f, t).map(|e| e.1);
        for t in ["👀", "😋", "🔥", "❤️", "🇧🇷", "👨‍👩‍👧", "👍🏽", "1️⃣", "🏳️‍🌈"] {
            assert_eq!(one(t), Some(t.len()), "{t}");
        }
        assert_eq!(one("👀😋"), Some("👀".len()));
        assert_eq!((one("a"), one("7 rings"), one("é"), one("日"), one("©")), (None, None, None, None, None));
        let (id, _) = emoji_at(&f, "🔥").unwrap();
        let px = emoji_pixels(&f, id, 32).unwrap();
        let lit = px.chunks(4).filter(|p| p[3] > 200).count();
        assert!((250..900).contains(&lit), "{lit}");
        assert!(px.chunks(4).any(|p| p[0] > 200 && p[2] < 120));
        // Nothing may be cut off at the edges.
        assert!((0..32).all(|i| px[i * 4 + 3] < 250 || px[(31 * 32 + i) * 4 + 3] < 250));
    }
}
