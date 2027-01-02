'use strict';

// The 3D views' shaders, for WebGL2 (GLSL ES 3.00). Each says which of the
// reference's it is modelled on; the lights and their strengths are the
// reference's own numbers.
(function (GL) {
  const head = '#version 300 es\nprecision highp float;\nprecision highp int;\n';

  // The two lights every shaded thing is lit by, in eye space
  // (resources/shaders/140/gouraud.vs, gouraud_light.vs).
  const lights = `
#define INTENSITY_CORRECTION 0.6
// normalized values for (-0.6/1.31, 0.6/1.31, 1./1.31)
const vec3 LIGHT_TOP_DIR = vec3(-0.4574957, 0.4574957, 0.7624929);
#define LIGHT_TOP_DIFFUSE    (0.8 * INTENSITY_CORRECTION)
#define LIGHT_TOP_SPECULAR   (0.125 * INTENSITY_CORRECTION)
#define LIGHT_TOP_SHININESS  20.0
// normalized values for (1./1.43, 0.2/1.43, 1./1.43)
const vec3 LIGHT_FRONT_DIR = vec3(0.6985074, 0.1397015, 0.6985074);
#define LIGHT_FRONT_DIFFUSE  (0.3 * INTENSITY_CORRECTION)
#define INTENSITY_AMBIENT    0.3
// x = diffuse and ambient, y = specular.
vec2 lit(vec3 eye_position, vec3 eye_normal) {
  vec2 intensity;
  float NdotL = max(dot(eye_normal, LIGHT_TOP_DIR), 0.0);
  intensity.x = INTENSITY_AMBIENT + NdotL * LIGHT_TOP_DIFFUSE;
  intensity.y = LIGHT_TOP_SPECULAR * pow(max(dot(-normalize(eye_position), reflect(-LIGHT_TOP_DIR, eye_normal)), 0.0), LIGHT_TOP_SHININESS);
  NdotL = max(dot(eye_normal, LIGHT_FRONT_DIR), 0.0);
  intensity.x += NdotL * LIGHT_FRONT_DIFFUSE;
  return intensity;
}
`;

  // How much of a place the light does not reach, seen from the light:
  // 5 × 5 samples round it, for a soft edge (phong.fs `shadow_shade`,
  // printbed_shadow.fs).
  const shadowed = `
uniform highp sampler2D u_shadow_map;
uniform mat4 u_shadow_matrix;
uniform float u_shadow_texel;
float shadowed(vec3 world, float bias) {
  vec4 seen = u_shadow_matrix * vec4(world, 1.0);
  vec3 at = seen.xyz / seen.w * 0.5 + 0.5;
  if (any(lessThan(at, vec3(0.0))) || any(greaterThan(at, vec3(1.0)))) return 0.0;
  float sum = 0.0;
  for (int x = -2; x <= 2; ++x)
    for (int y = -2; y <= 2; ++y)
      sum += at.z - bias > texture(u_shadow_map, at.xy + vec2(float(x), float(y)) * u_shadow_texel).r ? 1.0 : 0.0;
  return sum / 25.0;
}
`;

  const S = {};

  // Objects, the bed's model, the shells in Preview and the tool marker:
  // resources/shaders/140/gouraud.vs and gouraud.fs (objects, with the
  // part outside the print volume darkened), gouraud_light.vs and
  // gouraud_light.fs (the rest, with `u_emission`).
  //
  // A vertex is 16 bytes: position, the face's normal, and a mark that
  // says which colour of `u_palette` its triangle takes. `u_tint` with an
  // alpha of zero or more is used in place of the palette.
  S.mesh = {
    vertex: `${head}${lights}
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec3 a_normal;
layout(location = 2) in float a_mark;
uniform mat4 u_view_model;
uniform mat4 u_projection;
uniform mat3 u_view_normal;
uniform mat4 u_model;
uniform sampler2D u_palette;
uniform vec4 u_tint;
// Multiplies the alpha of what is drawn; with u_ghost, every colour is
// drawn at that alpha whatever its own (the shells of Preview).
uniform float u_alpha;
uniform bool u_ghost;
// 0: only what is opaque. 1: only what is not. 2: everything.
uniform int u_pass;
// The normals' matrix of u_model, for what faces down (u_slope).
uniform mat3 u_model_normal;
out vec2 v_intensity;
out vec4 v_color;
out vec3 v_world;
out float v_world_nz;
out vec3 v_eye;
out vec3 v_eye_normal;
void main() {
  vec4 color = u_tint.a >= 0.0 ? u_tint : texelFetch(u_palette, ivec2(int(a_mark + 0.5), 0), 0);
  if (u_ghost) color.a = 1.0;
  bool opaque = color.a * u_alpha >= 0.999;
  if ((u_pass == 0 && !opaque) || (u_pass == 1 && opaque)) {
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    return;
  }
  vec3 eye_normal = normalize(u_view_normal * a_normal);
  vec4 position = u_view_model * vec4(a_position, 1.0);
  v_intensity = lit(position.xyz, eye_normal);
  v_eye = position.xyz;
  v_eye_normal = eye_normal;
  v_color = vec4(color.rgb, color.a * u_alpha);
  v_world = (u_model * vec4(a_position, 1.0)).xyz;
  v_world_nz = normalize(u_model_normal * a_normal).z;
  gl_Position = u_projection * position;
}`,
    fragment: `${head}${shadowed}
uniform float u_emission;
// The print volume the object belongs in: least and greatest corners.
// Fragments outside it are darker (gouraud.fs, print_volume, rectangle
// and circle); over a round bed u_volume_round is its middle and radius,
// else 0.
uniform bool u_volume;
uniform vec3 u_volume_min;
uniform vec3 u_volume_max;
uniform vec3 u_volume_round;
// A section view (the painting tools' "Section view"): what has
// dot(normal, p) > offset in the world is cut away (u_clip: normal, offset).
uniform bool u_clipped;
uniform vec4 u_clip;
// The cut tool's two sides (GLGizmoCut.cpp, the canvas's colour clip
// plane, gouraud.fs): what has dot(normal, p) > offset in the world takes
// u_split_upper, the rest u_split_lower (u_split_plane: normal, offset).
uniform bool u_split;
uniform vec4 u_split_plane;
uniform vec3 u_split_upper;
uniform vec3 u_split_lower;
// Each side shown (1), a ghost of itself (less), or not at all (under 0):
// the cut tool's "Show halves" (gouraud.fs, its alpha a side).
uniform vec2 u_split_alpha;
// What faces down more steeply than this is marked (mm_gouraud.fs, its
// slope detection: under -2, nothing): what is near the bed light blue, an
// overhang half the colour set's own, red.
uniform float u_slope;
uniform vec3 u_overhang;
// "X-Ray" (xray.fs): each surface a thin layer of its own colour, that
// covers more the more edge-on it is seen; both its faces are drawn.
uniform bool u_xray;
// "Realistic View" (phong.fs): lit pixel by pixel, with a soft round window
// reflected; and how dark a shadow on it is, 0 for none.
uniform bool u_phong;
uniform float u_shadow;
const vec3 KEY = vec3(-0.4574957, 0.4574957, 0.7624929);
const vec3 FRONT = vec3(0.6985074, 0.1397015, 0.6985074);
vec3 phong(vec3 color, vec3 normal, vec3 view) {
  float diffuse = 0.25 + max(dot(normal, KEY), 0.0) * 0.85 * 0.6 + max(dot(normal, FRONT), 0.0) * 0.35 * 0.6;
  float specular = 0.35 * 0.6 * pow(max(dot(normal, normalize(KEY + view)), 0.0), 32.0)
    + 0.12 * 0.6 * pow(max(dot(normal, normalize(FRONT + view)), 0.0), 16.0);
  // compute_window_reflection
  vec3 thrown = normalize(reflect(-KEY, normal));
  vec2 uv = thrown.xy / (1.0 + max(thrown.z, 0.3)) * 2.2;
  float blur = 0.12 + fwidth(uv).x * 0.8 * 1.5;
  float window = 1.0 - smoothstep(0.5 - blur, 0.5, length(uv));
  float fresnel = pow(1.0 - max(dot(normal, view), 0.0), 1.2);
  window = clamp(window * (0.15 + 0.15 * fresnel) * smoothstep(-0.4, 0.6, thrown.z), 0.0, 0.25);
  return vec3(specular + window) + color * diffuse;
}
in vec3 v_eye;
in vec3 v_eye_normal;
in vec2 v_intensity;
in vec4 v_color;
in vec3 v_world;
in float v_world_nz;
out vec4 out_color;
void main() {
  if (u_clipped && dot(v_world, u_clip.xyz) > u_clip.w) discard;
  vec3 color = v_color.rgb;
  if (u_xray) {
    float facing = abs(dot(normalize(v_eye_normal), normalize(-v_eye)));
    out_color = vec4(color, mix(0.65, 0.12, facing * facing) * v_color.a);
    return;
  }
  float side_alpha = 1.0;
  if (u_split) {
    bool upper = dot(v_world, u_split_plane.xyz) > u_split_plane.w;
    color = upper ? u_split_upper : u_split_lower;
    side_alpha = upper ? u_split_alpha.x : u_split_alpha.y;
    if (side_alpha < 0.0) discard;
  }
  if (u_slope > -2.0) {
    if (v_world.z < 0.1 && v_world.z > -0.1) color = vec3(0.73, 1.0, 1.0);
    else if (v_world_nz < u_slope - 0.0001) color = color * 0.5 + u_overhang * 0.5;
  }
  if (u_volume && (any(lessThan(v_world, u_volume_min)) || any(greaterThan(v_world, u_volume_max)) ||
      (u_volume_round.z > 0.0 && distance(v_world.xy, u_volume_round.xy) > u_volume_round.z)))
    color = mix(color, vec3(0.0), 0.3333);
  // An emission under 0 draws the colour as it is, unlit (the sliced
  // file's picture without light, Plater.cpp generate_thumbnail with
  // no lighting).
  if (u_emission < -0.5) {
    out_color = vec4(color, v_color.a * side_alpha);
    return;
  }
  vec3 normal = normalize(v_eye_normal);
  vec3 shown = u_phong ? phong(color, normal, normalize(-v_eye)) : vec3(v_intensity.y) + color * (v_intensity.x + u_emission);
  if (u_shadow > 0.0) shown *= 1.0 - u_shadow * shadowed(v_world, mix(0.0004, 0.004, clamp(1.0 - dot(normal, KEY), 0.0, 1.0)));
  out_color = vec4(clamp(shown, 0.0, 1.0), v_color.a * side_alpha);
}`,
  };

  // One colour, unlit: resources/shaders/140/flat.vs and flat.fs. The
  // bed's plane, the plates' fills, the axes, and objects drawn as what
  // they are for picking and for the selection's mask.
  S.flat = {
    vertex: `${head}
layout(location = 0) in vec3 a_position;
uniform mat4 u_matrix;
void main() { gl_Position = u_matrix * vec4(a_position, 1.0); }`,
    fragment: `${head}
uniform vec4 u_color;
out vec4 out_color;
void main() { out_color = u_color; }`,
  };

  // The shadow on a plate: resources/shaders/140/printbed_shadow.vs and
  // printbed_shadow.fs.
  S.shadow = {
    vertex: `${head}
layout(location = 0) in vec3 a_position;
uniform mat4 u_matrix;
uniform float u_up;
out vec3 v_world;
void main() {
  v_world = a_position;
  gl_Position = u_matrix * vec4(a_position.xy, a_position.z + u_up, 1.0);
}`,
    fragment: `${head}${shadowed}
uniform float u_shadow;
in vec3 v_world;
out vec4 out_color;
void main() {
  float dark = shadowed(v_world, 0.0004);
  if (dark <= 0.0) discard;
  out_color = vec4(0.0, 0.0, 0.0, u_shadow * dark);
}`,
  };

  // "SSAO ambient occlusion": the finished scene darkened where its depth
  // says a surface sits in a crease (resources/shaders/140/ssao.fs), and its
  // depth put where what is drawn next looks for it.
  S.creases = {
    vertex: `${head}
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); }`,
    fragment: `${head}
uniform sampler2D u_scene;
uniform highp sampler2D u_depth;
uniform mat4 u_projection;
uniform float u_far;
uniform vec3 u_up;
out vec4 out_color;
float deep(ivec2 pixel) {
  return texelFetch(u_depth, clamp(pixel, ivec2(0), textureSize(u_depth, 0) - 1), 0).r;
}
// Where a pixel's surface is before the eye.
vec3 before(ivec2 pixel) {
  ivec2 size = textureSize(u_depth, 0);
  vec3 seen = vec3((vec2(clamp(pixel, ivec2(0), size - 1)) + 0.5) / vec2(size), deep(pixel)) * 2.0 - 1.0;
  bool perspective = u_projection[2][3] < 0.0;
  float z = perspective ? -u_projection[3][2] / (seen.z + u_projection[2][2]) : (seen.z - u_projection[3][2]) / u_projection[2][2];
  vec2 across = perspective ? (seen.xy + vec2(u_projection[2][0], u_projection[2][1])) * -z : seen.xy - vec2(u_projection[3][0], u_projection[3][1]);
  return vec3(across / vec2(u_projection[0][0], u_projection[1][1]), z);
}
const float SLOPE_MIN = 0.08;
const float SLOPE_MAX = 0.60;
const ivec2 ROUND[12] = ivec2[12](
  ivec2(1, 0), ivec2(-1, 0), ivec2(0, 1), ivec2(0, -1),
  ivec2(1, 1), ivec2(-1, 1), ivec2(1, -1), ivec2(-1, -1),
  ivec2(2, 0), ivec2(-2, 0), ivec2(0, 2), ivec2(0, -2));
void main() {
  ivec2 pixel = ivec2(gl_FragCoord.xy);
  vec3 color = texelFetch(u_scene, pixel, 0).rgb;
  float depth = deep(pixel);
  // As deep as the surface gets within the pixel, so that a line laid on
  // it is not lost in it.
  float slant = 0.0;
  for (int axis = 0; axis < 2; axis++) {
    ivec2 step = axis == 0 ? ivec2(1, 0) : ivec2(0, 1);
    slant += min(abs(deep(pixel + step) - depth), abs(depth - deep(pixel - step)));
  }
  gl_FragDepth = min(depth + slant, 1.0);
  if (depth >= 0.9999) {
    out_color = vec4(color, 1.0);
    return;
  }
  vec3 here = before(pixel);
  vec3 normal = cross(before(pixel + ivec2(1, 0)) - here, before(pixel + ivec2(0, 1)) - here);
  float size = length(normal);
  normal = size > 1e-8 ? normal / size : vec3(0.0, 0.0, 1.0);
  int radius = int(mix(2.0, 4.0, -here.z / u_far));
  float hidden = 0.0;
  for (int i = 0; i < 12; i++) {
    vec3 way = before(pixel + ROUND[i] * radius) - here;
    float reach = length(way);
    float rise = reach > 1e-6 ? dot(way, normal) / reach : 0.0;
    float part = clamp((rise - SLOPE_MIN) / (SLOPE_MAX - SLOPE_MIN), 0.0, 1.0);
    hidden += part * part;
  }
  float least = mix(0.45, 0.70, clamp(dot(normal, u_up), 0.0, 1.0));
  out_color = vec4(color * clamp(1.0 - hidden / 12.0 * 0.6, least, 1.0), 1.0);
}`,
  };

  // Lines of a width in pixels, each a quad facing the viewer: what the
  // reference's dashed_thick_lines geometry shader makes of a line
  // (resources/shaders/140/dashed_thick_lines.gs), without the dashes.
  // WebGL draws lines one pixel wide and has no geometry shaders.
  S.line = {
    vertex: `${head}
layout(location = 0) in vec2 a_corner;
layout(location = 1) in vec3 a_from;
layout(location = 2) in vec3 a_to;
uniform mat4 u_matrix;
uniform vec2 u_viewport;
uniform float u_width;
void main() {
  vec4 from = u_matrix * vec4(a_from, 1.0);
  vec4 to = u_matrix * vec4(a_to, 1.0);
  vec2 a = from.xy / from.w * u_viewport;
  vec2 b = to.xy / to.w * u_viewport;
  vec2 along = b - a;
  float reach = length(along);
  vec2 across = reach > 0.0 ? vec2(-along.y, along.x) / reach : vec2(0.0, 1.0);
  vec4 here = mix(from, to, a_corner.x);
  here.xy += across * a_corner.y * u_width / u_viewport * here.w;
  gl_Position = here;
}`,
    fragment: `${head}
uniform vec4 u_color;
out vec4 out_color;
void main() { out_color = u_color; }`,
  };

  // A picture on the bed: resources/shaders/140/printbed.vs and
  // printbed.fs. With u_plain, the picture's own colour and alpha (the
  // plates' numbers and names); else the reference's bed, the picture
  // over a grey that darkens towards the corners.
  S.picture = {
    vertex: `${head}
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec2 a_uv;
uniform mat4 u_matrix;
out vec2 v_uv;
void main() {
  v_uv = a_uv;
  gl_Position = u_matrix * vec4(a_position, 1.0);
}`,
    fragment: `${head}
const vec3 back_color_dark = vec3(0.235, 0.235, 0.235);
const vec3 back_color_light = vec3(0.365, 0.365, 0.365);
uniform sampler2D u_picture;
uniform bool u_plain;
uniform bool u_transparent;
in vec2 v_uv;
out vec4 out_color;
void main() {
  vec4 fore = texture(u_picture, v_uv);
  if (u_plain) {
    out_color = vec4(fore.rgb, u_transparent ? fore.a * 0.25 : fore.a);
    return;
  }
  vec3 back = mix(back_color_light, back_color_dark, smoothstep(0.0, 0.5, length(abs(v_uv) - vec2(0.5))));
  out_color = vec4(mix(back, fore.rgb, fore.a), u_transparent ? fore.a : 1.0);
}`,
  };

  // A texture on a part as it is laid on it ("Texture displacement"),
  // lit a little by how the surface stands; once, or repeated.
  S.skin = {
    vertex: `${head}
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec2 a_uv;
uniform mat4 u_matrix;
uniform mat4 u_view;
out vec2 v_uv;
out vec3 v_at;
void main() {
  v_uv = a_uv;
  v_at = (u_view * vec4(a_position, 1.0)).xyz;
  gl_Position = u_matrix * vec4(a_position, 1.0);
}`,
    fragment: `${head}
uniform sampler2D u_picture;
uniform float u_alpha;
uniform bool u_once;
in vec2 v_uv;
in vec3 v_at;
out vec4 out_color;
void main() {
  if (u_once && (v_uv.x < 0.0 || v_uv.x > 1.0 || v_uv.y < 0.0 || v_uv.y > 1.0)) discard;
  vec3 normal = normalize(cross(dFdx(v_at), dFdy(v_at)));
  out_color = vec4(texture(u_picture, v_uv).rgb * (0.6 + 0.4 * abs(normal.z)), u_alpha);
}`,
  };

  // What colour a value of a range has; for the vertex shader of a print's
  // lines, and for its fragment shader where the value changes along one.
  const ranged = `
// Row 0: a colour for each feature. Row 1: for each filament. Row 2: the
// eleven colours of a range, least first.
uniform sampler2D u_palette;
// Least, greatest, and how many different values there are.
uniform vec3 u_range;

vec3 palette(int row, int index) {
  return texelFetch(u_palette, ivec2(index, row), 0).rgb * 255.0;
}

// libvgcode ColorRange::get_color_at, a linear range.
vec3 ranged_in(float value, float least, float most) {
  if (u_range.z < 0.5) return palette(2, 0);
  value = clamp(value, least, most);
  float step_size = (most - least) / 10.0;
  float t = step_size > 0.0 ? (value - least) / step_size : 0.0;
  int low = clamp(int(t), 0, 10);
  int high = min(low + 1, 10);
  float part = t - float(low);
  return floor((1.0 - part) * palette(2, low) + part * palette(2, high));
}

vec3 ranged(float value) {
  return ranged_in(value, u_range.x, u_range.y);
}
`;

  // The lines of a print and the moves between them: libvgcode's
  // segments shader (src/libvgcode/src/Shaders.hpp). Each move is a box
  // with a rhombus for a cross-section, as wide and as high as the line
  // laid; only the half facing the viewer is built, from eight vertices,
  // and each end has a tip that fills the outside of a bend.
  //
  // libvgcode keeps its moves in textures and looks them up by number;
  // here the same moves are one buffer of 32-byte records (the layout is
  // in api/scene.rs), bound twice a record apart, so each instance has
  // the move before it (where it starts) and itself (where it ends).
  // What each move's colour is, the reference works out on the processor
  // and uploads again when the view changes; here the shader works it
  // out, so changing the view or hiding a feature uploads nothing.
  //
  // Where the colour changes along a move (`changing`: the actual speed and
  // flow) more is handed from the vertices to the pixels, which is most of
  // what a print of millions of moves costs; so those views have a program
  // of their own.
  const segments = (changing) => ({
    vertex: `${head}${changing ? '#define CHANGING\n' : ''}
#define POINTY_CAPS
#define FIX_TWISTING
layout(location = 0) in float a_corner;
layout(location = 1) in vec3 a_from;
layout(location = 2) in float a_from_turn;
layout(location = 3) in vec3 a_to;
layout(location = 4) in float a_feedrate;
layout(location = 5) in vec2 a_height_width;
layout(location = 6) in float a_turn;
layout(location = 7) in float a_temperature;
layout(location = 8) in vec4 a_what;
// What the page has worked out for the move in the view shown.
layout(location = 9) in float a_value;
// How fast the move starts, gets and ends, in tenths of a mm/s, and how much
// of it is behind when it has got to its speed and when it leaves it.
layout(location = 10) in vec3 a_speeds;
layout(location = 11) in vec2 a_parts;
layout(location = 12) in float a_layer;
uniform mat4 u_view;
uniform mat4 u_projection;
uniform vec3 u_camera;
// Where the plate stands in the scene.
uniform vec3 u_origin;
// 0 line type, 1 filament, 2 speed, 3 layer height, 4 line width, 5 flow,
// 6 fan speed, 7 temperature, 8 acceleration, 9 layer time, 10 the same by
// its logarithm, 11 actual speed, 12 jerk, 13 actual flow, 14 pressure advance.
uniform int u_view_type;
// The layers the slider's thumbs are on, and how bright the others are;
// less than 0 for as bright.
uniform ivec2 u_lit_layers;
uniform float u_dim;
// A bit for each feature that is shown, and for each of the first 32
// filaments that is hidden.
uniform int u_features;
uniform int u_hidden_filaments;
// Half the height of the view in pixels; and how far a line too thin to show
// its shape is lit evenly, 1 for all the way.
uniform float u_pixels;
uniform float u_even;
uniform bool u_travels;
uniform bool u_wipes;
uniform vec3 u_travel_color;
uniform vec3 u_wipe_color;
// The colour, and the light that falls on it: taken where a pixel is covered,
// as a side of a line is often narrower than one, and its light would be read
// from beyond its edge.
flat out vec3 v_base;
centroid out float v_light;
#ifdef CHANGING
// What the colour goes by: whether it changes, how far along, the speeds, the
// parts, and what a speed is times to be the value.
flat out float v_changes;
out float v_along;
flat out vec3 v_speeds;
flat out vec2 v_parts;
flat out vec2 v_scale;
#endif
${ranged}
const vec3 light_top_dir = vec3(-0.4574957, 0.4574957, 0.7624929);
const float light_top_diffuse = 0.6 * 0.8;
const float light_top_specular = 0.6 * 0.25;
const float light_top_shininess = 20.0;
const vec3 light_front_dir = vec3(0.6985074, 0.1397015, 0.6985074);
const float light_front_diffuse = 0.6 * 0.2;
const float ambient = 0.2;
const float emission = 0.15;
const vec3 UP = vec3(0.0, 0.0, 1.0);
// libvgcode Types.hpp: DEFAULT_TRAVELS_RADIUS_MM, DEFAULT_WIPES_RADIUS_MM.
const float travel_size = 0.1;

float direct_lighting(vec3 eye_position, vec3 eye_normal) {
  float top_diffuse = light_top_diffuse * max(dot(eye_normal, light_top_dir), 0.0);
  float front_diffuse = light_front_diffuse * max(dot(eye_normal, light_front_dir), 0.0);
  float top_specular = light_top_specular * pow(max(dot(-normalize(eye_position), reflect(-light_top_dir, eye_normal)), 0.0), light_top_shininess);
  return top_diffuse + front_diffuse + top_specular;
}

// The same in even steps of the logarithm.
vec3 ranged_log(float value) {
  return ranged_in(log(max(value, u_range.x)), log(u_range.x), log(u_range.y));
}

void main() {
  int vertex_id = int(a_corner + 0.5);
  int kind = int(a_what.x + 0.5);
  int feature = int(a_what.y + 0.5);
  int filament = int(a_what.z + 0.5);
  float height = travel_size;
  float width = travel_size;
  bool shown = false;
  if (kind == 2) {
    height = a_height_width.x * 0.001;
    width = a_height_width.y * 0.001;
    bool hidden = filament >= 1 && filament <= 32 && ((u_hidden_filaments >> (filament - 1)) & 1) == 1;
    shown = ((u_features >> feature) & 1) == 1 && !hidden;
  } else if (kind == 1) {
    shown = u_travels;
  } else if (kind == 3) {
    shown = u_wipes;
  }
  if (!shown) {
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    return;
  }

  vec3 pos_a = a_from + u_origin;
  vec3 pos_b = a_to + u_origin;
  // A line is laid under the nozzle: its middle is half its height down
  // (ViewerImpl.cpp, where the positions are uploaded).
  if (kind == 2) {
    pos_a.z -= 0.5 * height;
    pos_b.z -= 0.5 * height;
  }
  vec3 line = pos_b - pos_a;
  float line_len = length(line);
  vec3 line_dir;
  if (line_len < 1e-4)
    line_dir = vec3(1.0, 0.0, 0.0);
  else
    line_dir = line / line_len;
  vec3 line_right_dir;
  if (abs(dot(line_dir, UP)) > 0.9)
    line_right_dir = normalize(cross(vec3(1.0, 0.0, 0.0), line_dir));
  else
    line_right_dir = normalize(cross(line_dir, UP));
  vec3 line_up_dir = normalize(cross(line_right_dir, line_dir));

  const vec2 horizontal_vertical_view_signs_array[16] = vec2[](
    // horizontal view (from right)
    vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, 0.0), vec2(0.0, -1.0),
    vec2(0.0, -1.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, 0.0),
    // vertical view (from top)
    vec2(0.0, 1.0), vec2(-1.0, 0.0), vec2(0.0, 0.0), vec2(1.0, 0.0),
    vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(-1.0, 0.0), vec2(0.0, 0.0));

  vec3 endpoint_pos = vertex_id < 4 ? pos_a : pos_b;
  float angle = (vertex_id < 4 ? a_from_turn : a_turn) * 0.0001;

#ifdef FIX_TWISTING
  vec3 to_a = u_camera - pos_a;
  vec3 to_b = u_camera - pos_b;
  vec3 closer_pos = dot(to_a, to_a) < dot(to_b, to_b) ? pos_a : pos_b;
  vec3 camera_view_dir = normalize(closer_pos - u_camera);
#else
  vec3 camera_view_dir = normalize(endpoint_pos - u_camera);
#endif
  vec3 diagonal_dir_border = normalize(height * line_up_dir + width * line_right_dir);
  bool is_vertical_view = abs(dot(camera_view_dir, line_up_dir)) / abs(dot(diagonal_dir_border, line_up_dir)) >
    abs(dot(camera_view_dir, line_right_dir)) / abs(dot(diagonal_dir_border, line_right_dir));

  vec2 signs = horizontal_vertical_view_signs_array[vertex_id + 8 * int(is_vertical_view)];
  float view_right_sign = sign(dot(-camera_view_dir, line_right_dir));
  float view_top_sign = sign(dot(-camera_view_dir, line_up_dir));
  float half_height = 0.5 * height;
  float half_width = 0.5 * width;
  vec3 horizontal_dir = half_width * line_right_dir;
  vec3 vertical_dir = half_height * line_up_dir;
  float horizontal_sign = signs.x * view_right_sign;
  float vertical_sign = signs.y * view_top_sign;
  vec3 pos = endpoint_pos + horizontal_sign * horizontal_dir + vertical_sign * vertical_dir;
  if (vertex_id == 2 || vertex_id == 7) {
    float line_dir_sign = (vertex_id == 2) ? -1.0 : 1.0;
    if (angle == 0.0) {
#ifdef POINTY_CAPS
      // There the path changes or ends: a pointy cap.
      pos += line_dir_sign * line_dir * half_width;
#endif
    } else {
      // A tip that fills the outside of the bend.
      pos += line_dir_sign * line_dir * half_width * sin(abs(angle) * 0.5);
      pos += sign(angle) * horizontal_dir * cos(abs(angle) * 0.5);
    }
  }

  vec3 eye_position = (u_view * vec4(pos, 1.0)).xyz;
  // A wipe is drawn a little nearer, over the line it follows.
  if (kind == 3) eye_position.z += 0.05;
  vec3 eye_normal = (u_view * vec4(normalize(pos - endpoint_pos), 0.0)).xyz;

  float light = direct_lighting(eye_position, eye_normal);
  // A line less than four pixels wide shows its light side in one pixel and
  // its dark one in the next, as it happens, which makes rings and blotches
  // of a curved surface. There the light differs less across each side, from
  // four pixels down to two (the C++ slicer does the like in its showcase
  // look: libvgcode Shaders.hpp, smooth_normal): the edge in the middle and
  // those beside it each get nearer to the light between them.
  if (u_even > 0.0 && vertex_id != 2 && vertex_id != 7) {
    vec3 eye_right = (u_view * vec4(line_right_dir * view_right_sign, 0.0)).xyz;
    vec3 eye_up = (u_view * vec4(line_up_dir * view_top_sign, 0.0)).xyz;
    vec3 middle = is_vertical_view ? eye_up : eye_right;
    vec3 beside = is_vertical_view ? eye_right : eye_up;
    vec2 halves = is_vertical_view ? vec2(half_height, half_width) : vec2(half_width, half_height);
    // How wide the wider side is on the screen, across the line as it is seen.
    bool perspective = u_projection[2][3] < 0.0;
    vec3 over = cross((u_view * vec4(line_dir, 0.0)).xyz, perspective ? normalize(eye_position) : vec3(0.0, 0.0, -1.0));
    float wide = dot(halves, abs(vec2(dot(middle, over), dot(beside, over)))) / max(length(over), 1e-4);
    wide *= u_pixels * u_projection[1][1] / (perspective ? max(-eye_position.z, 1e-3) : 1.0);
    float even = clamp(2.0 - wide, 0.0, 1.0) * u_even;
    if (even > 0.0) {
      float other = vertex_id == 0 || vertex_id == 5 ? 0.5 * (direct_lighting(eye_position, beside) + direct_lighting(eye_position, -beside)) : direct_lighting(eye_position, middle);
      light = mix(light, 0.5 * (light + other), even);
    }
  }

  // What colour the move is (ViewerImpl.cpp get_vertex_color).
  vec3 rgb;
  float changes = 0.0;
  float section = height * (width - height) + 0.7853982 * height * height;
  if (u_view_type == 11 || (u_view_type == 13 && kind == 2)) {
    changes = 1.0;
  } else if (kind != 2 && u_view_type == 2) {
    rgb = ranged(a_feedrate);
  } else if (kind != 2 && (u_view_type == 8 || u_view_type == 12)) {
    rgb = ranged(a_value);
  } else if (kind == 1) {
    rgb = u_view_type == 1 ? palette(1, filament) : u_travel_color;
  } else if (kind == 3) {
    rgb = u_wipe_color;
  } else if (u_view_type == 0) {
    rgb = palette(0, feature);
  } else if (u_view_type == 1) {
    rgb = palette(1, filament);
  } else if (u_view_type == 2) {
    rgb = ranged(a_feedrate);
  } else if (u_view_type == 3) {
    rgb = ranged(height);
  } else if (u_view_type == 4) {
    rgb = ranged(width);
  } else if (u_view_type == 5) {
    // What a line of this width and height takes for each millimetre of
    // it, times how fast it is laid.
    rgb = ranged(a_feedrate * section);
  } else if (u_view_type == 6) {
    rgb = ranged(a_what.w);
  } else if (u_view_type == 7) {
    rgb = ranged(a_temperature);
  } else if (u_view_type == 10) {
    rgb = ranged_log(a_value);
  } else {
    rgb = ranged(a_value);
  }
  int layer = int(a_layer + 0.5);
  float dim = u_dim < 0.0 || layer == u_lit_layers.x || layer == u_lit_layers.y ? 1.0 : u_dim;
  if (dim < 1.0) rgb = floor(rgb * dim);
  v_base = rgb / 255.0;
  v_light = ambient + emission + light;
#ifdef CHANGING
  v_changes = changes;
  v_along = vertex_id < 4 ? 0.0 : 1.0;
  v_speeds = a_speeds * 0.1;
  v_parts = a_parts;
  v_scale = vec2(u_view_type == 13 ? section : 1.0, dim);
#endif
  gl_Position = u_projection * vec4(eye_position, 1.0);
}`,
    fragment: `${head}${changing ? '#define CHANGING\n' : ''}
flat in vec3 v_base;
centroid in float v_light;
out vec4 out_color;
#ifdef CHANGING
flat in float v_changes;
in float v_along;
flat in vec3 v_speeds;
flat in vec2 v_parts;
flat in vec2 v_scale;
${ranged}
#endif
void main() {
  vec3 base = v_base;
#ifdef CHANGING
  if (v_changes > 0.5) {
    // The square of the speed goes evenly along the way.
    vec3 squares = v_speeds * v_speeds;
    float along = clamp(v_along, 0.0, 1.0);
    float square = squares.y;
    if (along < v_parts.x) square = mix(squares.x, squares.y, along / v_parts.x);
    else if (along > v_parts.y) square = mix(squares.y, squares.z, (along - v_parts.y) / max(1.0 - v_parts.y, 1e-5));
    base = ranged(sqrt(max(square, 0.0)) * v_scale.x) / 255.0 * v_scale.y;
  }
#endif
  out_color = vec4(clamp(base * v_light, 0.0, 1.0), 1.0);
}`,
  });
  S.segments = segments(false);
  S.changing = segments(true);

  // The marks of a print (retractions, seams, tool changes): libvgcode's
  // options shader (src/libvgcode/src/Shaders.hpp), a two-ended cone for
  // each, as wide and as high as the line it is on, times a factor.
  S.options = {
    vertex: `${head}
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec3 a_normal;
layout(location = 2) in vec3 a_at;
layout(location = 3) in vec2 a_height_width;
layout(location = 4) in float a_kind;
layout(location = 5) in float a_layer;
uniform mat4 u_view;
uniform ivec2 u_lit_layers;
uniform float u_dim;
uniform mat4 u_projection;
uniform vec3 u_origin;
uniform float u_scaling;
// A bit for each kind of mark that is shown, and each kind's colour.
uniform int u_kinds;
uniform vec3 u_colors[8];
out vec3 v_color;
const vec3 light_top_dir = vec3(-0.4574957, 0.4574957, 0.7624929);
const float light_top_diffuse = 0.6 * 0.8;
const float light_top_specular = 0.6 * 0.125;
const float light_top_shininess = 20.0;
const vec3 light_front_dir = vec3(0.6985074, 0.1397015, 0.6985074);
const float light_front_diffuse = 0.6 * 0.3;
const float ambient = 0.3;
const float emission = 0.25;
float lighting(vec3 eye_position, vec3 eye_normal) {
  float top_diffuse = light_top_diffuse * max(dot(eye_normal, light_top_dir), 0.0);
  float front_diffuse = light_front_diffuse * max(dot(eye_normal, light_front_dir), 0.0);
  float top_specular = light_top_specular * pow(max(dot(-normalize(eye_position), reflect(-light_top_dir, eye_normal)), 0.0), light_top_shininess);
  return ambient + top_diffuse + front_diffuse + top_specular + emission;
}
void main() {
  int kind = int(a_kind + 0.5);
  if (((u_kinds >> kind) & 1) == 0) {
    gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
    return;
  }
  vec2 height_width = a_height_width;
  vec3 offset = a_at + u_origin - vec3(0.0, 0.0, 0.5 * height_width.x);
  height_width *= u_scaling;
  vec3 scale = vec3(height_width.y, height_width.y, height_width.x);
  vec3 eye_position = (u_view * vec4(scale * a_position + offset, 1.0)).xyz;
  // Nearer than the line it is on, so that it shows.
  eye_position.z += 0.1;
  vec3 eye_normal = normalize((u_view * vec4(a_normal / scale, 0.0)).xyz);
  int layer = int(a_layer + 0.5);
  float dim = u_dim < 0.0 || layer == u_lit_layers.x || layer == u_lit_layers.y ? 1.0 : u_dim;
  v_color = u_colors[kind] * dim * lighting(eye_position, eye_normal);
  gl_Position = u_projection * vec4(eye_position, 1.0);
}`,
    fragment: `${head}
in vec3 v_color;
out vec4 out_color;
void main() { out_color = vec4(clamp(v_color, 0.0, 1.0), 1.0); }`,
  };

  // What is selected, marked: resources/shaders/140/selection_composite.fs,
  // its "Thin" style. The selection is drawn into a mask; where the mask
  // ends, a crisp outline, and over the selection a faint grey.
  S.outline = {
    vertex: `${head}
layout(location = 0) in vec2 a_position;
out vec2 v_uv;
void main() {
  v_uv = a_position * 0.5 + 0.5;
  gl_Position = vec4(a_position, 0.0, 1.0);
}`,
    fragment: `${head}
uniform sampler2D u_mask;
uniform vec3 u_outline_color;
uniform float u_fill_alpha;
uniform float u_outline_width;
uniform float u_rim_width;
uniform float u_rim_alpha;
uniform vec2 u_texel;
const float fillGray = 0.4;
const float diagonal = 0.70710678;
in vec2 v_uv;
out vec4 out_color;
float fullCoverage(vec2 offsetPixels) {
  return texture(u_mask, v_uv + offsetPixels * u_texel).a;
}
// Largest selection coverage on a ring of the given radius in pixels (8 directions).
float ringCoverage(float radius) {
  float d = radius * diagonal;
  float axes = max(max(fullCoverage(vec2(radius, 0.0)), fullCoverage(vec2(-radius, 0.0))),
                   max(fullCoverage(vec2(0.0, radius)), fullCoverage(vec2(0.0, -radius))));
  float diagonals = max(max(fullCoverage(vec2(d, d)), fullCoverage(vec2(-d, d))),
                        max(fullCoverage(vec2(d, -d)), fullCoverage(vec2(-d, -d))));
  return max(axes, diagonals);
}
void main() {
  float coverage = fullCoverage(vec2(0.0));
  float outside = 1.0 - coverage;
  float line = clamp(max(ringCoverage(u_outline_width), ringCoverage(u_outline_width * 0.5)) * outside, 0.0, 1.0);
  float rim = 0.0;
  if (u_rim_alpha > 0.0)
    rim = clamp(ringCoverage(u_outline_width + u_rim_width) * outside * (1.0 - line), 0.0, 1.0) * u_rim_alpha;
  float fillCoverage = coverage * u_fill_alpha;
  float compositeAlpha = clamp(fillCoverage + line + rim, 0.0, 1.0);
  vec3 compositeColor = vec3(fillGray) * fillCoverage + u_outline_color * line;
  // The colour comes multiplied by its alpha already.
  out_color = vec4(compositeColor, compositeAlpha);
}`,
  };

  // The pictures of a view that stands still added up, and their average
  // shown (still.js).
  S.average = {
    vertex: `${head}
layout(location = 0) in vec2 a_position;
void main() { gl_Position = vec4(a_position, 0.0, 1.0); }`,
    fragment: `${head}
uniform sampler2D u_picture;
uniform sampler2D u_under;
uniform float u_times;
uniform float u_part;
out vec4 out_color;
void main() {
  ivec2 at = ivec2(gl_FragCoord.xy);
  vec3 color = texelFetch(u_picture, at, 0).rgb * u_times;
  out_color = vec4(mix(color, texelFetch(u_under, at, 0).rgb, u_part), 1.0);
}`,
  };

  GL.shaders = S;
})(window.EdgeGL);
