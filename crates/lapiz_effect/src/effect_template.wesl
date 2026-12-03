@if(DISPATCH_ONCE)
alias DispatchIndex = u32;
@if(DISPATCH_EVERY_BUFFER_ELEMENT)
alias DispatchIndex = u32;
@if(DISPATCH_EVERY_OUTPUT_LAYER_PIXEL || DISPATCH_EVERY_INPUT_LAYER_PIXEL)
alias DispatchIndex = vec2i;

fn graph(dispatch_index: DispatchIndex) {
    __codegen_compiled_graph();
}

@if(EVAL && (DISPATCH_ONCE || DISPATCH_EVERY_BUFFER_ELEMENT))
@compute @workgroup_size(1, 1, 1)
fn eval() {
    graph(0u);
}

@if(EVAL && (DISPATCH_EVERY_OUTPUT_LAYER_PIXEL || DISPATCH_EVERY_INPUT_LAYER_PIXEL))
@compute @workgroup_size(1, 1, 1)
fn eval() {
    graph(vec2i(0));
}

@if(!EVAL && DISPATCH_ONCE)
@compute @workgroup_size(1, 1, 1)
fn main() {
    __codegen_dispatch_setup();
    graph(dispatch_index);
}

@if(!EVAL && DISPATCH_EVERY_BUFFER_ELEMENT)
@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) id: vec3u) {
    __codegen_dispatch_setup();
    graph(dispatch_index);
}

@if(!EVAL && (DISPATCH_EVERY_OUTPUT_LAYER_PIXEL || DISPATCH_EVERY_INPUT_LAYER_PIXEL))
@compute @workgroup_size(16, 16, 1)
fn main(@builtin(global_invocation_id) id: vec3u) {
    __codegen_dispatch_setup();
    graph(dispatch_index);
}
