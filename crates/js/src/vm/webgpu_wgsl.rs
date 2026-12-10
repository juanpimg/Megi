//! Pure-Rust WGSL compute shader subset parser and deterministic CPU executor,
//! ported from the former Boa runtime (M10#1) for the native VM.

pub const MAX_WORKGROUPS_PER_DIM: u32 = 1024;
pub const MAX_INVOCATIONS: u32 = 65_536;

pub(super) trait BufferBytes {
    fn bytes(&self) -> &[u8];
    fn bytes_mut(&mut self) -> &mut [u8];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ElemKind {
    U32,
    I32,
    F32,
}

#[derive(Clone, Debug)]
pub(super) struct StorageBinding {
    pub group: u32,
    pub binding: u32,
    pub var_name: String,
    pub elem: ElemKind,
}

#[derive(Clone, Debug)]
pub(super) struct Statement {
    pub target_var: String,
    pub target_index: Expr,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub(super) enum Expr {
    LiteralU(u32),
    LiteralI(i32),
    LiteralF(f32),
    InvocationId(char),
    Index {
        var: String,
        idx: Box<Expr>,
    },
    Binary {
        op: char,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct WgslProgram {
    pub bindings: Vec<StorageBinding>,
    pub entry_name: String,
    pub workgroup_size: (u32, u32, u32),
    pub statements: Vec<Statement>,
}

pub(super) fn parse_wgsl(code: &str) -> Result<WgslProgram, String> {
    let mut bindings = Vec::new();
    let header_end = code.find("@compute").unwrap_or(code.len());
    for decl in code[..header_end].split(';') {
        let t = decl.trim();
        if t.contains("@group(") && t.contains("@binding(") && t.contains("var<storage") {
            let group = extract_paren_u32(t, "@group(")?;
            let binding = extract_paren_u32(t, "@binding(")?;
            let after_gt = t
                .split_once('>')
                .ok_or_else(|| "malformed storage var".to_owned())?
                .1;
            let (var_part, ty_part) = after_gt
                .split_once(':')
                .ok_or_else(|| "missing type annotation in storage var".to_owned())?;
            let var_name = var_part.trim().to_owned();
            let elem = if ty_part.contains("i32") {
                ElemKind::I32
            } else if ty_part.contains("f32") {
                ElemKind::F32
            } else {
                ElemKind::U32
            };
            bindings.push(StorageBinding {
                group,
                binding,
                var_name,
                elem,
            });
        }
    }

    let wg_idx = code
        .find("@workgroup_size(")
        .ok_or_else(|| "missing @workgroup_size in WGSL compute shader".to_owned())?;
    let wg_tail = &code[wg_idx + "@workgroup_size(".len()..];
    let wg_end = wg_tail
        .find(')')
        .ok_or_else(|| "unclosed @workgroup_size".to_owned())?;
    let dims: Vec<u32> = wg_tail[..wg_end]
        .split(',')
        .filter_map(|s| s.trim().parse::<u32>().ok())
        .collect();
    let workgroup_size = (
        dims.first().copied().unwrap_or(1).max(1),
        dims.get(1).copied().unwrap_or(1).max(1),
        dims.get(2).copied().unwrap_or(1).max(1),
    );

    let after_wg = &wg_tail[wg_end + 1..];
    let fn_idx = after_wg
        .find("fn ")
        .ok_or_else(|| "missing compute fn".to_owned())?;
    let after_fn = &after_wg[fn_idx + 3..];
    let paren_start = after_fn
        .find('(')
        .ok_or_else(|| "missing compute fn params".to_owned())?;
    let entry_name = after_fn[..paren_start].trim().to_owned();
    let brace_open = after_fn
        .find('{')
        .ok_or_else(|| "missing compute fn body".to_owned())?;
    let params = &after_fn[paren_start + 1..brace_open];
    let id_param = extract_id_param_name(params).unwrap_or_else(|| "id".to_owned());

    let body_start = &after_fn[brace_open + 1..];
    let brace_close = body_start
        .rfind('}')
        .ok_or_else(|| "unclosed compute fn body".to_owned())?;
    let body = &body_start[..brace_close];

    let mut statements = Vec::new();
    for raw_stmt in body.split(';') {
        let s = raw_stmt.trim();
        if s.is_empty() {
            continue;
        }
        let (lhs, rhs) = s
            .split_once('=')
            .ok_or_else(|| format!("unsupported WGSL statement: {s}"))?;
        let (target_var, target_index) = parse_indexed(lhs.trim(), &id_param)?;
        let value = parse_expr(rhs.trim(), &id_param)?;
        statements.push(Statement {
            target_var,
            target_index,
            value,
        });
    }

    Ok(WgslProgram {
        bindings,
        entry_name,
        workgroup_size,
        statements,
    })
}

pub(super) fn execute_dispatch<B: BufferBytes>(
    program: &WgslProgram,
    entry_point: &str,
    bound: &[(u32, u32, usize)],
    buffers: &mut [B],
    workgroups: (u32, u32, u32),
) -> Result<(), String> {
    if !entry_point.is_empty() && entry_point != program.entry_name {
        return Err(format!("unknown WGSL entryPoint: {entry_point}"));
    }
    let (wx, wy, wz) = workgroups;
    if wx > MAX_WORKGROUPS_PER_DIM || wy > MAX_WORKGROUPS_PER_DIM || wz > MAX_WORKGROUPS_PER_DIM {
        return Err("WebGPU workgroup count limit exceeded".to_owned());
    }
    let total_x = wx.saturating_mul(program.workgroup_size.0);
    let total_y = wy.saturating_mul(program.workgroup_size.1);
    let total_z = wz.saturating_mul(program.workgroup_size.2);
    let total_inv = total_x.saturating_mul(total_y).saturating_mul(total_z);
    if total_inv > MAX_INVOCATIONS {
        return Err("WebGPU total invocation cap exceeded".to_owned());
    }

    let lookup_buf = |var_name: &str| -> Option<(usize, ElemKind)> {
        let b = program.bindings.iter().find(|b| b.var_name == var_name)?;
        let buf_id = bound
            .iter()
            .find(|&&(g, bind, _)| g == b.group && bind == b.binding)
            .map(|&(_, _, id)| id)?;
        Some((buf_id, b.elem))
    };

    for gz in 0..total_z {
        for gy in 0..total_y {
            for gx in 0..total_x {
                let id = [gx, gy, gz];
                for stmt in &program.statements {
                    let Some((dst_id, dst_elem)) = lookup_buf(&stmt.target_var) else {
                        continue;
                    };
                    let idx = eval_expr_f64(&stmt.target_index, id, &lookup_buf, buffers).max(0.0)
                        as usize;
                    let val = eval_expr_f64(&stmt.value, id, &lookup_buf, buffers);
                    write_elem(buffers[dst_id].bytes_mut(), idx, dst_elem, val);
                }
            }
        }
    }
    Ok(())
}

fn eval_expr_f64<B: BufferBytes>(
    expr: &Expr,
    id: [u32; 3],
    lookup: &impl Fn(&str) -> Option<(usize, ElemKind)>,
    buffers: &[B],
) -> f64 {
    match expr {
        Expr::LiteralU(v) => f64::from(*v),
        Expr::LiteralI(v) => f64::from(*v),
        Expr::LiteralF(v) => f64::from(*v),
        Expr::InvocationId(axis) => f64::from(match axis {
            'x' => id[0],
            'y' => id[1],
            _ => id[2],
        }),
        Expr::Index { var, idx } => {
            let Some((buf_id, kind)) = lookup(var) else {
                return 0.0;
            };
            let i = eval_expr_f64(idx, id, lookup, buffers).max(0.0) as usize;
            read_elem(buffers[buf_id].bytes(), i, kind)
        }
        Expr::Binary { op, lhs, rhs } => {
            let l = eval_expr_f64(lhs, id, lookup, buffers);
            let r = eval_expr_f64(rhs, id, lookup, buffers);
            match op {
                '+' => l + r,
                '-' => l - r,
                '*' => l * r,
                '/' => {
                    if r == 0.0 {
                        0.0
                    } else {
                        l / r
                    }
                }
                _ => 0.0,
            }
        }
    }
}

fn read_elem(bytes: &[u8], idx: usize, kind: ElemKind) -> f64 {
    let off = idx.saturating_mul(4);
    let Some(chunk) = bytes.get(off..off + 4) else {
        return 0.0;
    };
    let arr = [chunk[0], chunk[1], chunk[2], chunk[3]];
    match kind {
        ElemKind::U32 => f64::from(u32::from_le_bytes(arr)),
        ElemKind::I32 => f64::from(i32::from_le_bytes(arr)),
        ElemKind::F32 => f64::from(f32::from_le_bytes(arr)),
    }
}

fn write_elem(bytes: &mut [u8], idx: usize, kind: ElemKind, val: f64) {
    let off = idx.saturating_mul(4);
    let Some(dst) = bytes.get_mut(off..off + 4) else {
        return;
    };
    let encoded = match kind {
        ElemKind::U32 => (val as u32).to_le_bytes(),
        ElemKind::I32 => (val as i32).to_le_bytes(),
        ElemKind::F32 => (val as f32).to_le_bytes(),
    };
    dst.copy_from_slice(&encoded);
}

fn extract_paren_u32(line: &str, prefix: &str) -> Result<u32, String> {
    let start = line
        .find(prefix)
        .ok_or_else(|| format!("missing {prefix}"))?;
    let tail = &line[start + prefix.len()..];
    let end = tail.find(')').ok_or_else(|| format!("unclosed {prefix}"))?;
    tail[..end]
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("invalid integer in {prefix}"))
}

fn extract_id_param_name(params: &str) -> Option<String> {
    let idx = params.find("global_invocation_id")?;
    let tail = &params[idx + "global_invocation_id".len()..];
    let after = tail.split_once(')')?.1;
    let name = after.split_once(':')?.0.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_owned())
    }
}

fn parse_indexed(text: &str, id_param: &str) -> Result<(String, Expr), String> {
    let open = text
        .find('[')
        .ok_or_else(|| format!("expected buffer indexing in {text}"))?;
    let close = text
        .rfind(']')
        .ok_or_else(|| format!("unclosed '[' in {text}"))?;
    let var = text[..open].trim().to_owned();
    let idx = parse_expr(text[open + 1..close].trim(), id_param)?;
    Ok((var, idx))
}

fn parse_expr(text: &str, id_param: &str) -> Result<Expr, String> {
    parse_add_sub(text.trim(), id_param)
}

fn parse_add_sub(text: &str, id_param: &str) -> Result<Expr, String> {
    if let Some((pos, op)) = find_top_level_op(text, &['+', '-']) {
        let lhs = parse_add_sub(&text[..pos], id_param)?;
        let rhs = parse_mul_div(&text[pos + 1..], id_param)?;
        return Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        });
    }
    parse_mul_div(text, id_param)
}

fn parse_mul_div(text: &str, id_param: &str) -> Result<Expr, String> {
    if let Some((pos, op)) = find_top_level_op(text, &['*', '/']) {
        let lhs = parse_mul_div(&text[..pos], id_param)?;
        let rhs = parse_atom(&text[pos + 1..], id_param)?;
        return Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        });
    }
    parse_atom(text, id_param)
}

fn parse_atom(text: &str, id_param: &str) -> Result<Expr, String> {
    let t = text.trim();
    if t.starts_with('(') && t.ends_with(')') {
        return parse_expr(&t[1..t.len() - 1], id_param);
    }
    if let Some(axis_str) = t.strip_prefix(&format!("{id_param}."))
        && let Some(axis) = axis_str.chars().next()
        && matches!(axis, 'x' | 'y' | 'z')
    {
        return Ok(Expr::InvocationId(axis));
    }
    if t.contains('[') && t.ends_with(']') {
        let (var, idx) = parse_indexed(t, id_param)?;
        return Ok(Expr::Index {
            var,
            idx: Box::new(idx),
        });
    }
    if let Some(u) = t.strip_suffix('u')
        && let Ok(val) = u.parse::<u32>()
    {
        return Ok(Expr::LiteralU(val));
    }
    if let Some(i) = t.strip_suffix('i')
        && let Ok(val) = i.parse::<i32>()
    {
        return Ok(Expr::LiteralI(val));
    }
    if let Ok(val) = t.parse::<u32>() {
        return Ok(Expr::LiteralU(val));
    }
    if let Ok(val) = t.parse::<f32>() {
        return Ok(Expr::LiteralF(val));
    }
    Err(format!("unsupported WGSL atom: {t}"))
}

fn find_top_level_op(text: &str, ops: &[char]) -> Option<(usize, char)> {
    let mut paren = 0i32;
    let mut bracket = 0i32;
    for (idx, ch) in text.char_indices().rev() {
        match ch {
            ')' => paren += 1,
            '(' => paren -= 1,
            ']' => bracket += 1,
            '[' => bracket -= 1,
            _ if paren == 0 && bracket == 0 && ops.contains(&ch) && idx > 0 => {
                return Some((idx, ch));
            }
            _ => {}
        }
    }
    None
}
