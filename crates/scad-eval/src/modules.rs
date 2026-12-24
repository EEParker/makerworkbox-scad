//! Module calls: built-in geometry, control flow and user-defined modules.

use crate::builtins::text_params;
use crate::color::parse_color;
use crate::edges::EdgeForm;
use crate::interpreter::{ArgValue, EvalResult, Interpreter};
use crate::message::MessageKind;
use crate::node::{
    FileRef, Fragments, IDENTITY, ImportParams, LinearExtrude, Matrix, Modifiers, Node, NodeKind, Offset, RotateExtrude,
};
use crate::program::{Body, Instance, Module};
use crate::scope::{Children, Scope};
use crate::sketch::{Recording, is_sketch_module};
use crate::trig::{cos_degrees, sin_degrees};
use crate::value::Value;
use scad_syntax::ast::{Expr, ExprKind};
use scad_syntax::{Span, Symbol};
use std::rc::Rc;
use std::sync::Arc;

/// Every built-in module, for the editor's completion list.
#[rustfmt::skip]
pub const MODULE_NAMES: &[&str] = &[
    "assert", "chamfer_edges", "children", "circle", "color", "cube", "cylinder", "difference", "echo", "fill",
    "fillet_edges", "for", "group", "hull", "if", "import", "intersection", "intersection_for", "let", "linear_extrude",
    "minkowski", "mirror", "multmatrix", "offset", "polygon", "polyhedron", "projection", "render", "resize", "rotate",
    "rotate_extrude", "scale", "sketch", "sphere", "square", "surface", "text", "translate", "union",
];

const DEFAULT_HEIGHT: f64 = 100.0;
const DEFAULT_DPI: f64 = 72.0;

/// Modules that make a shape of their own and ignore children.
const LEAF_MODULES: [&str; 10] =
    ["circle", "cube", "cylinder", "import", "polygon", "polyhedron", "sphere", "square", "surface", "text"];

/// What is left to do for a call after its arguments are known.
enum Plan {
    /// The call makes no object at all.
    Nothing,
    /// An object without children.
    Object(NodeKind),
    /// The children are those of a block.
    Block(NodeKind, Arc<Body>, Rc<Scope>),
    /// The same for a block whose objects are not shown.
    Hidden(Arc<Body>, Rc<Scope>),
    /// The body of a module, in a scope that has its variables.
    Module(Arc<Module>, Rc<Scope>),
    Loop(NodeKind),
    /// Some objects of a block, by their index.
    Some(Arc<Body>, Rc<Scope>, Vec<usize>),
    Sketch(Fragments),
}

impl Interpreter<'_> {
    pub(crate) fn instances(&mut self, body: &Body, scope: &Rc<Scope>, out: &mut Vec<Node>) -> EvalResult<()> {
        for instance in &body.instances {
            out.extend(self.instance(instance, scope)?);
        }
        Ok(())
    }

    /// Evaluates a block in its own scope.
    fn block(&mut self, body: &Arc<Body>, parent: &Rc<Scope>) -> EvalResult<Vec<Node>> {
        let mut nodes = Vec::new();
        if body.instances.is_empty() && body.assignments.is_empty() {
            return Ok(nodes);
        }
        self.with_specials(|this| {
            let scope = this.block_scope(body, parent)?;
            this.instances(body, &scope, &mut nodes)
        })?;
        Ok(nodes)
    }

    #[inline(never)]
    fn block_scope(&mut self, body: &Arc<Body>, parent: &Rc<Scope>) -> EvalResult<Rc<Scope>> {
        let scope = Rc::new(Scope::with_body(Some(parent.clone()), body.clone()));
        self.assignments(body, &scope)?;
        Ok(scope)
    }

    // The next functions call each other once per level of the model. Browsers have a small stack, so
    // they leave everything to others that needs many variables.

    fn instance(&mut self, instance: &Instance, scope: &Rc<Scope>) -> EvalResult<Option<Node>> {
        let result = self.nested("module", instance.name.as_str(), instance.span, |this| {
            this.with_specials(|this| {
                let plan = this.plan(instance, scope)?;
                this.follow(instance, scope, plan)
            })
        });
        self.finished(instance, result)
    }

    #[inline(never)]
    fn finished(
        &mut self,
        instance: &Instance,
        result: EvalResult<Option<(NodeKind, Vec<Node>)>>,
    ) -> EvalResult<Option<Node>> {
        let node = self.traced(result, instance.span, || format!("called by '{}'", instance.name))?;
        Ok(node.map(|(kind, children)| Node { kind, children, modifiers: instance.modifiers, span: instance.span }))
    }

    /// Evaluates the objects that are left after `plan`.
    fn follow(
        &mut self,
        instance: &Instance,
        scope: &Rc<Scope>,
        plan: Plan,
    ) -> EvalResult<Option<(NodeKind, Vec<Node>)>> {
        let mut nodes = Vec::new();
        let kind = match plan {
            Plan::Nothing => return Ok(None),
            Plan::Object(kind) => kind,
            Plan::Block(kind, body, scope) => {
                nodes = self.block(&body, &scope)?;
                kind
            }
            Plan::Hidden(body, scope) => {
                self.block(&body, &scope)?;
                NodeKind::Group
            }
            Plan::Module(module, scope) => {
                let result = self.instances(&module.body, &scope, &mut nodes);
                self.leave_module(&module, &scope, result)?;
                NodeKind::Group
            }
            Plan::Loop(kind) => {
                self.for_each(&instance.args, scope, &mut |this, scope| {
                    nodes.extend(this.block(&instance.children, scope)?);
                    Ok(())
                })?;
                kind
            }
            Plan::Some(body, scope, indices) => {
                for index in indices {
                    nodes.extend(self.instance(&body.instances[index], &scope)?);
                }
                NodeKind::Flow
            }
            Plan::Sketch(fragments) => {
                self.block(&instance.children, scope)?;
                return self.finish_sketch(fragments, instance.span).map(Some);
            }
        };
        Ok(Some((kind, nodes)))
    }

    /// Does everything for a call except for the objects inside of it.
    #[inline(never)]
    fn plan(&mut self, instance: &Instance, scope: &Rc<Scope>) -> EvalResult<Plan> {
        if self.sketch.is_some() {
            let Modifiers { root, highlight, background, .. } = instance.modifiers;
            for (_, symbol) in [(root, '!'), (highlight, '#'), (background, '%')].iter().filter(|(set, _)| *set) {
                self.warn(format!("{symbol} has no effect inside sketch()"), instance.span);
            }
        }
        match self.module(instance.name, scope)? {
            Some((module, defining)) => {
                let scope = self.enter_module(instance, &module, &defining, scope)?;
                Ok(Plan::Module(module, scope))
            }
            None => self.builtin_module(instance, scope),
        }
    }

    /// Finds a user-defined module and the scope it was defined in.
    fn module(&mut self, name: Symbol, scope: &Rc<Scope>) -> EvalResult<Option<(Arc<Module>, Rc<Scope>)>> {
        let program = self.program;
        for scope in scope.chain() {
            if let Some(module) = scope.body.as_ref().and_then(|body| body.modules.get(&name)) {
                return Ok(Some((module.clone(), scope.clone())));
            }
            for &used in scope.unit.map_or(&[][..], |unit| &program.units[unit].uses).iter().rev() {
                if let Some(module) = program.units[used].body.modules.get(&name) {
                    return Ok(Some((module.clone(), self.unit_scope(used)?)));
                }
            }
        }
        Ok(None)
    }

    fn enter_module(
        &mut self,
        instance: &Instance,
        module: &Module,
        defining: &Rc<Scope>,
        caller: &Rc<Scope>,
    ) -> EvalResult<Rc<Scope>> {
        let args = self.args(&instance.args, caller)?;
        let children = Children { body: instance.children.clone(), scope: caller.clone() };
        let count = children.body.instances.len();
        let mut scope = Scope::with_body(Some(defining.clone()), module.body.clone());
        scope.children = Some(Rc::new(children));
        let scope = Rc::new(scope);
        scope.set(Symbol::new("$children"), (count as f64).into());
        self.push_special(Symbol::new("$children"), (count as f64).into());
        self.module_names.push(module.name);
        self.push_special(Symbol::new("$parent_modules"), (self.module_names.len() as f64).into());
        self.bind(&module.params, args, defining, &scope, instance.span)?;
        for assignment in &module.body.assignments {
            if module.params.iter().any(|param| param.name == assignment.name) && is_literal(&assignment.value) {
                let text = format!("Parameter \"{}\" is overwritten with a literal", assignment.name);
                self.warn(text, assignment.name_span);
            }
        }
        let result = self.assignments(&module.body, &scope);
        self.in_module(module, &scope, result)?;
        Ok(scope)
    }

    #[inline(never)]
    fn leave_module(&mut self, module: &Module, scope: &Rc<Scope>, result: EvalResult<()>) -> EvalResult<()> {
        self.in_module(module, scope, result)?;
        self.module_names.pop();
        Ok(())
    }

    /// Adds the call of a module to an error that comes from inside of it.
    fn in_module(&mut self, module: &Module, scope: &Rc<Scope>, result: EvalResult<()>) -> EvalResult<()> {
        self.traced(result, module.span, || {
            let argument = |param: &scad_syntax::ast::Param| {
                format!("{} = {}", param.name, scope.get_local(param.name).unwrap_or_default())
            };
            let arguments: Vec<String> = module.params.iter().map(argument).collect();
            format!("call of '{}({})'", module.name, arguments.join(", "))
        })
    }

    fn builtin_module(&mut self, instance: &Instance, scope: &Rc<Scope>) -> EvalResult<Plan> {
        let span = instance.span;
        let inside = |kind: NodeKind, scope: &Rc<Scope>| Plan::Block(kind, instance.children.clone(), scope.clone());
        match instance.name.as_str() {
            "if" => {
                let condition = match instance.args.first() {
                    Some(arg) => self.eval(&arg.value, scope)?.truthy(),
                    None => false,
                };
                let branch = if condition { Some(&instance.children) } else { instance.otherwise.as_ref() };
                let plan = |body: &Arc<Body>| Plan::Block(NodeKind::Flow, body.clone(), scope.clone());
                return Ok(branch.map_or(Plan::Nothing, plan));
            }
            // Lines and arcs have nothing in common that could be kept.
            "intersection_for" if self.sketch.is_some() => {}
            "for" | "intersection_for" => {
                let kind = if instance.name.as_str() == "for" { NodeKind::Flow } else { NodeKind::Intersection };
                return Ok(if instance.args.is_empty() { Plan::Object(kind) } else { Plan::Loop(kind) });
            }
            "let" => return Ok(inside(NodeKind::Flow, &self.let_scope(&instance.args, scope)?)),
            "assert" | "echo" => {
                if instance.name.as_str() == "echo" {
                    self.echo(&instance.args, scope, span)?;
                } else {
                    self.assert(&instance.args, scope, span)?;
                }
                if instance.children.instances.is_empty() {
                    // Its variables are evaluated all the same.
                    self.block(&instance.children, scope)?;
                    return Ok(Plan::Nothing);
                }
                return Ok(inside(NodeKind::Flow, scope));
            }
            "children" => return self.children_module(instance, scope),
            _ => {}
        }
        let mut args = self.args(&instance.args, scope)?;
        args.retain(|arg| match arg.name.filter(|name| name.is_special()) {
            Some(name) => {
                self.push_special(name, arg.value.clone());
                false
            }
            None => true,
        });
        let name = instance.name.as_str();
        let has_children = !instance.children.instances.is_empty();
        let is_leaf = LEAF_MODULES.contains(&name) || (self.sketch.is_some() && is_sketch_module(name));
        if has_children && is_leaf {
            self.warn(format!("module {}() does not support child modules", instance.name), span);
        }
        if self.sketch.is_some() {
            self.sketch_call(instance.name, &args, span);
            return Ok(Plan::Nothing);
        }
        if name == "sketch" {
            let [] = self.bind_builtin(&args, [], 0, span);
            let fragments = self.fragments(span);
            self.sketch = Some(Recording::default());
            return Ok(Plan::Sketch(fragments));
        }
        if let Some(form) = EdgeForm::of_module(name) {
            return Ok(match self.edge_blend(form, &args, span) {
                Some(blend) => inside(NodeKind::EdgeBlend(blend), scope),
                // After a mistake nothing is drawn, because it would lack the fillets.
                None => Plan::Hidden(instance.children.clone(), scope.clone()),
            });
        }
        let Some(kind) = self.geometry(instance.name, &args, span) else {
            self.warn(format!("Ignoring unknown module '{}'", instance.name), span);
            return Ok(Plan::Nothing);
        };
        Ok(if is_leaf { Plan::Object(kind) } else { inside(kind, scope) })
    }

    #[inline(never)]
    fn finish_sketch(&mut self, fragments: Fragments, span: Span) -> EvalResult<(NodeKind, Vec<Node>)> {
        let recording = self.sketch.take().unwrap_or_default();
        let outlines = self.solve_sketch(recording, span)?;
        Ok((NodeKind::Sketch { outlines, fragments }, Vec::new()))
    }

    /// `children()`, `children(index)`, `children([indices])` and `children(range)`.
    fn children_module(&mut self, instance: &Instance, scope: &Rc<Scope>) -> EvalResult<Plan> {
        let args = self.args(&instance.args, scope)?;
        for arg in &args {
            if let Some(name) = arg.name.filter(|name| name.is_special()) {
                self.push_special(name, arg.value.clone());
            }
        }
        // The children of the module this call is written in, not of the innermost running one.
        let Some(children) = scope.chain().find_map(|scope| scope.children.clone()) else {
            return Ok(Plan::Nothing);
        };
        let count = children.body.instances.len();
        let Some(selection) = args.iter().find(|arg| arg.name.is_none_or(|name| !name.is_special())) else {
            return Ok(Plan::Block(NodeKind::Flow, children.body.clone(), children.scope.clone()));
        };
        let indices: Vec<f64> = match &selection.value {
            Value::Number(index) => vec![*index],
            Value::List(items) => items.iter().filter_map(Value::number).collect(),
            Value::Range(range) if range.count() <= crate::value::MAX_RANGE_STEPS => range.iter().collect(),
            other => {
                let text =
                    format!("Bad parameter type ({other}) for children, only accept: empty, number, vector, range");
                self.warn(text, instance.span);
                return Ok(Plan::Nothing);
            }
        };
        let mut valid = Vec::with_capacity(indices.len());
        for index in indices {
            let index = index.trunc();
            if index >= 0.0 && index < count as f64 {
                valid.push(index as usize);
            } else {
                self.warn(format!("Children index ({index}) out of bounds ({count} children)"), instance.span);
            }
        }
        if valid.is_empty() {
            return Ok(Plan::Nothing);
        }
        let scope = self.block_scope(&children.body, &children.scope)?;
        Ok(Plan::Some(children.body.clone(), scope, valid))
    }

    /// Matches the arguments of a built-in to `names`. The first `positional` names also accept
    /// unnamed arguments. Missing arguments are `undef`.
    pub(crate) fn bind_builtin<const N: usize>(
        &mut self,
        args: &[ArgValue],
        names: [&str; N],
        positional: usize,
        span: Span,
    ) -> [Value; N] {
        let mut values = [const { Value::Undef }; N];
        let mut position = 0;
        let mut too_many = false;
        for ArgValue { name, value } in args {
            let index = match name {
                None => {
                    position += 1;
                    too_many |= position > positional;
                    (position <= positional).then(|| position - 1)
                }
                Some(name) if name.is_special() => None,
                Some(name) => {
                    let index = names.iter().position(|n| *n == name.as_str());
                    if index.is_none() {
                        self.warn(format!("variable \"{name}\" not specified as parameter"), span);
                    }
                    index
                }
            };
            if let Some(index) = index {
                values[index] = value.clone();
            }
        }
        if too_many {
            self.warn("Too many unnamed arguments supplied", span);
        }
        values
    }

    /// Radius from a radius or diameter argument; the diameter wins.
    fn radius(&mut self, radius: &Value, diameter: &Value, names: [&str; 2], span: Span) -> Option<f64> {
        let [radius_name, diameter_name] = names;
        match (radius.number(), diameter.number()) {
            (r, Some(d)) => {
                if r.is_some() {
                    let text = format!(
                        "Ignoring radius variable \"{radius_name}\" as diameter \"{diameter_name}\" is defined too."
                    );
                    self.warn(text, span);
                }
                Some(d / 2.0)
            }
            (r, None) => r,
        }
    }

    /// Creates the node of a built-in module, or `None` if the name is unknown.
    fn geometry(&mut self, name: Symbol, args: &[ArgValue], span: Span) -> Option<NodeKind> {
        Some(match name.as_str() {
            "group" => NodeKind::Group,
            "union" => NodeKind::Union,
            "difference" => NodeKind::Difference,
            "intersection" => NodeKind::Intersection,
            "hull" => NodeKind::Hull,
            "fill" => NodeKind::Fill,
            "minkowski" => {
                let [convexity] = self.bind_builtin(args, ["convexity"], 1, span);
                NodeKind::Minkowski { convexity: convexity.number().unwrap_or(0.0) }
            }
            "render" => {
                let [convexity] = self.bind_builtin(args, ["convexity"], 1, span);
                NodeKind::Render { convexity: convexity.number().unwrap_or(1.0) }
            }
            "projection" => {
                let [cut, convexity] = self.bind_builtin(args, ["cut", "convexity"], 1, span);
                NodeKind::Projection { cut: is_true(&cut), convexity: convexity.number().unwrap_or(0.0) }
            }
            "translate" => NodeKind::Transform(self.translate(args, span)),
            "rotate" => NodeKind::Transform(self.rotate(args, span)),
            "scale" => NodeKind::Transform(self.scale(args, span)),
            "mirror" => NodeKind::Transform(self.mirror(args, span)),
            "multmatrix" => {
                let [matrix] = self.bind_builtin(args, ["m"], 1, span);
                NodeKind::Transform(matrix_from(&matrix))
            }
            "color" => self.color(args, span),
            "resize" => self.resize(args, span),
            "offset" => self.offset(args, span),
            "linear_extrude" => self.linear_extrude(args, span),
            "rotate_extrude" => self.rotate_extrude(args, span),
            "cube" => {
                let [size, center] = self.bind_builtin(args, ["size", "center"], 2, span);
                let size = self.size(&size, "cube", "vec3", span).unwrap_or([1.0; 3]);
                NodeKind::Cube { size, center: is_true(&center) }
            }
            "square" => {
                let [size, center] = self.bind_builtin(args, ["size", "center"], 2, span);
                let size = self.size(&size, "square", "vec2", span).unwrap_or([1.0; 2]);
                NodeKind::Square { size, center: is_true(&center) }
            }
            "sphere" | "circle" => {
                let [r, d] = self.bind_builtin(args, ["r", "d"], 1, span);
                let fragments = self.fragments(span);
                let radius = self.radius(&r, &d, ["r", "d"], span).unwrap_or(1.0);
                if name.as_str() == "sphere" {
                    NodeKind::Sphere { radius, fragments }
                } else {
                    NodeKind::Circle { radius, fragments }
                }
            }
            "cylinder" => self.cylinder(args, span),
            "polygon" => self.polygon(args, span),
            "polyhedron" => self.polyhedron(args, span),
            "text" => NodeKind::Text(text_params(self, args, span)),
            "import" => self.import(args, span),
            "surface" => {
                let names = ["file", "center", "convexity", "invert"];
                let [file, center, _, invert] = self.bind_builtin(args, names, 3, span);
                let file = self.file_ref(file.str().unwrap_or(""), span);
                NodeKind::Surface { file, center: is_true(&center), invert: is_true(&invert) }
            }
            _ => return None,
        })
    }

    /// A size given as one number or as `N` numbers.
    fn size<const N: usize>(&mut self, value: &Value, module: &str, kind: &str, span: Span) -> Option<[f64; N]> {
        let size = value.number().map(|size| [size; N]).or_else(|| value.vector());
        if size.is_none() && !value.is_undef() {
            let text =
                format!("Unable to convert {module}(size={value}, ...) parameter to a number or a {kind} of numbers");
            self.warn(text, span);
        }
        size
    }

    fn cylinder(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let names = ["h", "r1", "r2", "center", "r", "d", "d1", "d2"];
        let [h, r1, r2, center, r, d, d1, d2] = self.bind_builtin(args, names, 4, span);
        let fragments = self.fragments(span);
        let both = self.radius(&r, &d, ["r", "d"], span);
        let bottom = self.radius(&r1, &d1, ["r1", "d1"], span);
        let top = self.radius(&r2, &d2, ["r2", "d2"], span);
        if both.is_some() && (bottom.is_some() || top.is_some()) {
            self.warn("Cylinder parameters ambiguous", span);
        }
        NodeKind::Cylinder {
            height: h.number().unwrap_or(1.0),
            radius1: bottom.or(both).unwrap_or(1.0),
            radius2: top.or(both).unwrap_or(1.0),
            center: is_true(&center),
            fragments,
        }
    }

    fn vector_or_warn(
        &mut self,
        value: &Value,
        call: &str,
        kinds: &str,
        default_z: f64,
        span: Span,
    ) -> Option<[f64; 3]> {
        let vector = value.vector3(default_z);
        if vector.is_none() {
            self.warn(format!("Unable to convert {call}({value}) parameter to {kinds}"), span);
        }
        vector
    }

    fn translate(&mut self, args: &[ArgValue], span: Span) -> Matrix {
        let [v] = self.bind_builtin(args, ["v"], 1, span);
        let mut matrix = IDENTITY;
        if let Some(offset) = self.vector_or_warn(&v, "translate", "a vec3 or vec2 of numbers", 0.0, span) {
            for (row, value) in matrix.iter_mut().zip(offset) {
                row[3] = value;
            }
        }
        matrix
    }

    fn scale(&mut self, args: &[ArgValue], span: Span) -> Matrix {
        let [v] = self.bind_builtin(args, ["v"], 1, span);
        let factors = v
            .number()
            .map(|factor| [factor; 3])
            .or_else(|| self.vector_or_warn(&v, "scale", "a number, a vec3 or vec2 of numbers or a number", 1.0, span));
        let mut matrix = IDENTITY;
        for (axis, factor) in factors.unwrap_or([1.0; 3]).into_iter().enumerate() {
            matrix[axis][axis] = factor;
        }
        matrix
    }

    fn mirror(&mut self, args: &[ArgValue], span: Span) -> Matrix {
        let [v] = self.bind_builtin(args, ["v"], 1, span);
        let normal =
            self.vector_or_warn(&v, "mirror", "a vec3 or vec2 of numbers", 0.0, span).unwrap_or([1.0, 0.0, 0.0]);
        let squared: f64 = normal.iter().map(|x| x * x).sum();
        let mut matrix = IDENTITY;
        if squared == 0.0 {
            return matrix;
        }
        for (i, row) in matrix.iter_mut().take(3).enumerate() {
            for (j, cell) in row.iter_mut().take(3).enumerate() {
                let product = -2.0 * normal[i] * normal[j] / squared;
                *cell = if i == j { 1.0 + product } else { product };
            }
        }
        matrix
    }

    fn rotate(&mut self, args: &[ArgValue], span: Span) -> Matrix {
        let [a, v] = self.bind_builtin(args, ["a", "v"], 2, span);
        if let Value::List(items) = &a {
            let angles: Vec<Option<f64>> = items.iter().map(Value::finite).collect();
            if angles.is_empty() || angles.len() > 3 || angles.contains(&None) {
                self.warn(format!("Problem converting rotate(a={a}) parameter"), span);
            }
            // An angle that is a number but not finite leaves a matrix that removes the object.
            let angle = |i: usize| items.get(i).and_then(Value::number).unwrap_or(0.0);
            return euler_rotation([angle(0), angle(1), angle(2)]);
        }
        let Some(angle) = a.finite() else {
            self.warn(format!("Problem converting rotate(a={a}) parameter"), span);
            return IDENTITY;
        };
        let axis = if v.is_undef() { [0.0, 0.0, 1.0] } else { v.vector3(0.0).unwrap_or([0.0, 0.0, 1.0]) };
        axis_rotation(angle, axis)
    }

    fn color(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let [c, alpha] = self.bind_builtin(args, ["c", "alpha"], 2, span);
        let mut color = [-1.0; 4];
        if let Value::List(items) = &c {
            color = [1.0; 4];
            for (slot, item) in color.iter_mut().zip(items.iter()) {
                *slot = item.number().unwrap_or(0.0);
                if !(0.0..=1.0).contains(slot) {
                    let text =
                        format!("color() expects numbers between 0.0 and 1.0. Value of {slot:.1} is out of range");
                    self.warn(text, span);
                }
            }
        } else if let Value::String(name) = &c {
            match parse_color(name) {
                Some(parsed) => color = parsed,
                None => {
                    self.warn(format!("Unable to parse color \"{name}\""), span);
                }
            }
        }
        if let Some(alpha) = alpha.number() {
            color[3] = alpha;
            if !(0.0..=1.0).contains(&alpha) {
                let text = format!("color() expects alpha between 0.0 and 1.0. Value of {alpha:.1} is out of range");
                self.warn(text, span);
            }
        }
        NodeKind::Color(color)
    }

    fn resize(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let [size, auto, convexity] = self.bind_builtin(args, ["newsize", "auto", "convexity"], 3, span);
        let component =
            |value: &Value, i: usize| value.list().and_then(|items| items.get(i)).cloned().unwrap_or_default();
        NodeKind::Resize {
            size: [0, 1, 2].map(|i| component(&size, i).finite().unwrap_or(0.0)),
            auto: match &auto {
                Value::List(_) => [0, 1, 2].map(|i| component(&auto, i).truthy()),
                other => [is_true(other); 3],
            },
            convexity: convexity.number().unwrap_or(0.0),
        }
    }

    fn offset(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let [r, delta, chamfer] = self.bind_builtin(args, ["r", "delta", "chamfer"], 1, span);
        let fragments = self.fragments(span);
        NodeKind::Offset(match (r.finite(), delta.finite()) {
            (Some(radius), delta) => {
                if delta.is_some() {
                    self.warn("Ignoring \"delta\" argument as \"r\" is defined too.", span);
                }
                Offset::Round { radius, fragments }
            }
            (None, Some(delta)) => Offset::Delta { delta, chamfer: is_true(&chamfer), fragments },
            (None, None) => Offset::Round { radius: 1.0, fragments },
        })
    }

    fn linear_extrude(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let names = ["height", "v", "center", "convexity", "twist", "slices", "segments", "scale", "h"];
        let [height, v, center, convexity, twist, slices, segments, scale, h] = self.bind_builtin(args, names, 2, span);
        let fragments = self.fragments(span);
        let height = if height.is_undef() { h } else { height };
        if !height.is_undef() && height.finite().is_none() {
            self.warn("height when specified should be a number", span);
        }
        let direction = v.vector::<3>();
        if !v.is_undef() && direction.is_none() {
            self.warn("v when specified should be a 3d vector", span);
        }
        let length = direction.map(|v| v.iter().map(|x| x * x).sum::<f64>().sqrt());
        // Only extruding upwards gives a solid.
        let upwards = direction.is_none_or(|v| v[2] > 0.0);
        let height = if upwards { height.finite().or(length).unwrap_or(DEFAULT_HEIGHT).max(0.0) } else { 0.0 };
        let unit = direction.zip(length).filter(|_| upwards).map(|(v, length)| v.map(|x| x / length));
        NodeKind::LinearExtrude(LinearExtrude {
            height,
            direction: unit.filter(|unit| *unit != [0.0, 0.0, 1.0]),
            center: is_true(&center),
            twist: twist.finite().unwrap_or(0.0),
            scale: scale.finite().map(|s| [s; 2]).or_else(|| scale.vector()).unwrap_or([1.0; 2]).map(|s| s.max(0.0)),
            slices: slices.finite().map(|n| n.trunc().max(1.0)),
            segments: segments.finite().map(|n| n.trunc().max(0.0)),
            convexity: convexity.finite().filter(|n| *n > 1.0),
            fragments,
        })
    }

    fn rotate_extrude(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let [angle, start, convexity, a] = self.bind_builtin(args, ["angle", "start", "convexity", "a"], 2, span);
        let fragments = self.fragments(span);
        let given = angle.finite().or_else(|| a.finite());
        NodeKind::RotateExtrude(RotateExtrude {
            angle: given.filter(|angle| angle.abs() <= 360.0).unwrap_or(360.0),
            // A full turn starts on the negative X axis, for compatibility with old versions.
            start: start.finite().unwrap_or(if given.is_some() { 0.0 } else { 180.0 }),
            convexity: convexity.finite().unwrap_or(2.0),
            fragments,
        })
    }

    fn polygon(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let [points, paths, convexity] = self.bind_builtin(args, ["points", "paths", "convexity"], 3, span);
        let points = self.points(&points, "vec2", span, |value| {
            value.vector::<2>().or_else(|| value.vector::<3>().map(|[x, y, _]| [x, y]))
        });
        let paths = match &paths {
            Value::List(items) if !items.is_empty() => {
                let single = items.first().is_some_and(|item| item.number().is_some());
                let paths = if single { vec![&paths] } else { items.iter().collect() };
                Some(self.index_lists(&paths, "paths", points.len(), span))
            }
            _ => None,
        };
        NodeKind::Polygon { points, paths, convexity: convexity.number().unwrap_or(1.0).max(1.0) }
    }

    fn polyhedron(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let names = ["points", "faces", "convexity", "triangles"];
        let [points, faces, convexity, triangles] = self.bind_builtin(args, names, 3, span);
        let points = self.points(&points, "vec3", span, |value| value.vector3(0.0));
        let faces = if faces.is_undef() && !triangles.is_undef() {
            let text = "polyhedron(triangles=[]) will be removed in future releases. Use polyhedron(faces=[]) instead.";
            self.message(MessageKind::Deprecated, text, Some(span));
            triangles
        } else {
            faces
        };
        let faces = match faces.list() {
            Some(items) => self.index_lists(&items.iter().collect::<Vec<_>>(), "faces", points.len(), span),
            None => {
                if !points.is_empty() {
                    self.warn(
                        format!("Unable to convert faces = {faces} to a vector of vector of point indices"),
                        span,
                    );
                }
                Vec::new()
            }
        };
        let faces = faces.into_iter().filter(|face| face.len() >= 3).collect();
        NodeKind::Polyhedron { points, faces, convexity: convexity.number().unwrap_or(1.0).max(1.0) }
    }

    fn points<const N: usize>(
        &mut self,
        value: &Value,
        kind: &str,
        span: Span,
        convert: impl Fn(&Value) -> Option<[f64; N]>,
    ) -> Vec<[f64; N]> {
        let Some(items) = value.list() else {
            self.warn(format!("Unable to convert points = {value} to a vector of coordinates"), span);
            return Vec::new();
        };
        let mut points = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let point = convert(item).filter(|point| point.iter().all(|x| x.is_finite()));
            if point.is_none() {
                self.warn(format!("Unable to convert points[{i}] = {item} to a {kind} of numbers"), span);
            }
            points.push(point.unwrap_or([0.0; N]));
        }
        points
    }

    fn index_lists(&mut self, lists: &[&Value], name: &str, count: usize, span: Span) -> Vec<Vec<usize>> {
        let mut result = Vec::with_capacity(lists.len());
        for (i, list) in lists.iter().enumerate() {
            let mut indices = Vec::new();
            for (j, item) in list.list().unwrap_or_default().iter().enumerate() {
                match item.number() {
                    Some(index) if index >= 0.0 && index < count as f64 => indices.push(index as usize),
                    Some(index) => {
                        self.warn(format!("Point index {index} is out of bounds (from {name}[{i}][{j}])"), span);
                    }
                    None => {
                        self.warn(format!("Unable to convert {name}[{i}][{j}] = {item} to a number"), span);
                    }
                }
            }
            result.push(indices);
        }
        result
    }

    fn import(&mut self, args: &[ArgValue], span: Span) -> NodeKind {
        let names = ["file", "layer", "convexity", "origin", "scale", "center", "dpi", "id"];
        let [file, layer, convexity, origin, scale, center, dpi, id] = self.bind_builtin(args, names, 5, span);
        NodeKind::Import(ImportParams {
            file: self.file_ref(file.str().unwrap_or(""), span),
            id: id.str().map(str::to_owned),
            layer: layer.str().map(str::to_owned),
            origin: origin.vector().unwrap_or([0.0; 2]),
            scale: scale.finite().filter(|scale| *scale > 0.0).unwrap_or(1.0),
            dpi: dpi.finite().filter(|dpi| *dpi > 0.0).unwrap_or(DEFAULT_DPI),
            center: is_true(&center),
            convexity: convexity.finite().unwrap_or(1.0).max(1.0),
            fragments: self.fragments(span),
        })
    }

    fn file_ref(&mut self, name: &str, span: Span) -> FileRef {
        let base = self.program.folder(span);
        match self.files.resolve(base, name).filter(|_| !name.is_empty()) {
            Some((path, data)) => FileRef { path, data: Some(data) },
            None if name.is_empty() => FileRef { path: String::new(), data: None },
            // Reported when the geometry is computed, because the object may be disabled.
            None => FileRef { path: crate::files::join_path(base, name), data: None },
        }
    }
}

fn is_literal(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Undef | ExprKind::Bool(_) | ExprKind::Number(_) | ExprKind::String(_) => true,
        ExprKind::List(items) => items.iter().all(is_literal),
        _ => false,
    }
}

/// Flags such as `center` only accept a boolean; anything else counts as false.
pub(crate) fn is_true(value: &Value) -> bool {
    matches!(value, Value::Bool(true))
}

fn matrix_from(value: &Value) -> Matrix {
    let mut matrix = IDENTITY;
    for (row, values) in matrix.iter_mut().zip(value.list().unwrap_or_default()) {
        for (cell, value) in row.iter_mut().zip(values.list().unwrap_or_default()) {
            *cell = value.finite().unwrap_or(*cell);
        }
    }
    let w = matrix[3][3];
    if w != 0.0 && w != 1.0 { matrix.map(|row| row.map(|x| x / w)) } else { matrix }
}

/// Rotation about X, then Y, then Z.
fn euler_rotation([x, y, z]: [f64; 3]) -> Matrix {
    let (sx, cx) = (sin_degrees(x), cos_degrees(x));
    let (sy, cy) = (sin_degrees(y), cos_degrees(y));
    let (sz, cz) = (sin_degrees(z), cos_degrees(z));
    [
        [cy * cz, cz * sx * sy - cx * sz, cx * cz * sy + sx * sz, 0.0],
        [cy * sz, cx * cz + sx * sy * sz, -cz * sx + cx * sy * sz, 0.0],
        [-sy, cy * sx, cx * cy, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
    .map(|row| row.map(|x| x + 0.0))
}

fn axis_rotation(angle: f64, axis: [f64; 3]) -> Matrix {
    let length = axis.iter().map(|x| x * x).sum::<f64>().sqrt();
    if length == 0.0 {
        return IDENTITY;
    }
    let [x, y, z] = axis.map(|v| v / length);
    let (s, c) = (sin_degrees(angle), cos_degrees(angle));
    let t = 1.0 - c;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y, 0.0],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x, 0.0],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
    .map(|row| row.map(|x| x + 0.0))
}
