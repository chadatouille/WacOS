//! main.cpp (5ª parte): o conteúdo — cabeçalho e linhas da lista, colunas e prévia, Cover Flow (Leopard), galeria,
//! grade de ícones e o retângulo de seleção.
#![allow(dead_code)]

use comum::windows::core::*;
use comum::windows::Foundation::Numerics::{Vector2, Vector3};
use comum::windows::Win32::Graphics::Direct2D::Common::*;
use comum::windows::Win32::Graphics::Direct2D::*;
use comum::windows::Win32::Graphics::DirectWrite::*;
use comum::*;

use crate::base::*;
use crate::desenho::*;
use crate::estado::*;
use crate::vistas::child_items;

pub unsafe fn draw_list_header(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush) {
    let (sw, _) = client_dip();
    let k = cols();
    let sbw = s().lay.sidebar_w;
    let (top, bottom) = (top_h(), top_h() + s().lay.header_h);
    let bb = br(b);
    let cols_: [(SortCol, &str, f32, f32, bool, bool); 5] = [
        (SortCol::Name, "Nome", k.name_l + 20.0, k.name_r, false, true), // no Finder o título começa sobre o ícone
        (SortCol::Size, "Tamanho", k.size_l, k.size_r, true, k.size),
        (SortCol::Kind, "Tipo", k.kind_l, k.kind_r, false, k.kind),
        (SortCol::Date, "Data de Modificação", k.date_l, k.date_r, false, k.date),
        (SortCol::Created, "Data de Criação", k.cr_l, k.cr_r, false, k.created),
    ];
    if !s().tahoe && crate::leopard_theme() {
        // Leopard: faixa branca com degradê leve, fio cinza embaixo, divisórias de cima a baixo e o ▲/▼ cheio
        if let Some(lb) = gradient(rt, &[(0.0, col(1.0, 1.0, 1.0, 1.0)), (1.0, col(0.92, 0.92, 0.92, 1.0))], pt(0.0, top), pt(0.0, bottom)) {
            rt.FillRectangle(&rf(sbw, top, sw, bottom), &lb);
        }
        b.SetColor(&col(0.62, 0.62, 0.62, 1.0));
        rt.DrawLine(pt(sbw, bottom - 0.5), pt(sw, bottom - 0.5), b, 1.0, None);
        let tfh = s().f.leo_header.clone();
        for (id, t, l, r, _, show) in cols_ {
            if !show {
                continue;
            }
            let l = if id == SortCol::Name { k.name_l + 20.0 } else { l };
            b.SetColor(&col(0.0, 0.0, 0.0, 0.88));
            text(rt, &tr(t), &tfh, rf(l, top, r - 16.0, bottom), &bb);
            if id == s().sort_col {
                let (ax, cy) = (r - 12.0, (top + bottom) / 2.0);
                b.SetColor(&col(0.25, 0.25, 0.25, 1.0));
                if s().sort_asc {
                    fill_poly(rt, &bb, &[pt(ax - 3.5, cy + 2.0), pt(ax + 3.5, cy + 2.0), pt(ax, cy - 2.5)]);
                } else {
                    fill_poly(rt, &bb, &[pt(ax - 3.5, cy - 2.0), pt(ax + 3.5, cy - 2.0), pt(ax, cy + 2.5)]);
                }
            }
            b.SetColor(&col(0.72, 0.72, 0.72, 1.0)); // divisória à direita da coluna, de cima a baixo
            let x = (r - 7.0).floor() + 0.5;
            rt.DrawLine(pt(x, top), pt(x, bottom - 1.0), b, 1.0, None);
        }
        return;
    }
    b.SetColor(&pal.content);
    rt.FillRectangle(&rf(sbw, top, sw, bottom), b);
    b.SetColor(&pal.line);
    rt.DrawLine(pt(sbw, bottom - 0.5), pt(sw, bottom - 0.5), b, 1.0, None);
    let f = &s().f;
    let (th, thl, thr) = (f.header.clone(), f.header_l.clone(), f.header_r.clone());
    for (id, t, l, r, right, show) in cols_ {
        if !show {
            continue;
        }
        b.SetColor(&if id == SortCol::Name { pal.text } else { pal.text2 }); // só o título da primeira coluna em destaque
        let rr_ = rf(l, top, if right { r - 14.0 } else { r }, bottom);
        text(rt, &tr(t), if right { &thr } else if id == SortCol::Name { &th } else { &thl }, rr_, &bb);
        if id == s().sort_col {
            // seta ˄/˅ do lado direito da coluna
            let (ax, cy) = (if right { r - 6.0 } else { r - 12.0 }, (top + bottom) / 2.0);
            b.SetColor(&pal.text2);
            if s().sort_asc {
                line(rt, &bb, ax - 3.0, cy + 1.5, ax, cy - 1.5, 1.3);
                line(rt, &bb, ax, cy - 1.5, ax + 3.0, cy + 1.5, 1.3);
            } else {
                line(rt, &bb, ax - 3.0, cy - 1.5, ax, cy + 1.5, 1.3);
                line(rt, &bb, ax, cy + 1.5, ax + 3.0, cy - 1.5, 1.3);
            }
        }
        if id != SortCol::Name {
            // divisória curta à esquerda da coluna
            b.SetColor(&pal.line);
            let x = l - 7.0;
            rt.DrawLine(pt(x, top + 7.0), pt(x, bottom - 7.0), b, 1.0, None);
        }
    }
}
pub unsafe fn draw_list_rows(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush) {
    build_rows();
    let c = content_rect();
    let k = cols();
    let dy = c.top - s().scroll;
    let dark = s().dark;
    let leo = crate::leopard_theme();
    // linhas alternadas também abaixo do último item, como no Finder
    let stripe = if leo {
        rgb(237, 243, 254, 1.0) // Leopard: as listras azul-claras do 10.5
    } else if dark {
        col(1.0, 1.0, 1.0, 0.035)
    } else {
        col(0.0, 0.0, 0.0, 0.03)
    };
    let bb = br(b);
    let f = &s().f;
    let (tf_row, tf_row_r, tf_group) = (f.row.clone(), f.row_r.clone(), f.group.clone());
    let (mut n, mut last_bottom) = (0, 0.0);
    let active = s().win_active;
    let rows = s().rows.clone();
    for row in &rows {
        last_bottom = row.y + row.h;
        if row.y + row.h + dy < (if items_scene() { 0.0 } else { c.top }) || row.y + dy > c.bottom {
            if row.item >= 0 {
                n += 1;
            }
            continue;
        }
        let (top, bottom) = (row.y + dy, row.y + dy + row.h);
        if row.item < 0 {
            // título do grupo
            b.SetColor(&pal.text2);
            text(rt, &row.title, &tf_group, rf(k.name_l + 4.0, top + 14.0, k.name_r, bottom), &bb);
            n = 0;
            continue;
        }
        let i = row.item as usize;
        let e = s().items[i].clone();
        let rr_ = rf(c.left + 8.0, top, c.right - 8.0, bottom);
        let sel_active = e.sel && active;
        if e.sel && leo {
            // Leopard: a faixa azul de ponta a ponta (cinza com a janela inativa)
            b.SetColor(&if active { rgb(56, 117, 215, 1.0) } else { rgb(212, 212, 212, 1.0) });
            rt.FillRectangle(&rf(c.left, top, c.right, bottom), b);
        } else if e.sel {
            fill_rr(rt, b, rr_, 5.0, if active { pal.accent } else { pal.inactive_sel });
        } else if n % 2 == 1 {
            b.SetColor(&stripe);
            rt.FillRectangle(&rf(c.left, top, c.right, bottom), b);
        }
        if i as i32 == s().drop_hi {
            stroke_rr(rt, b, inflate(rr_, -1.0), 5.0, pal.accent, 2.0);
        }
        n += 1;
        draw_entry_icon(rt, &e, to_view(icon_doc(i)), b);
        let main = if sel_active { col(1.0, 1.0, 1.0, 1.0) } else { pal.text };
        let second = if sel_active {
            col(1.0, 1.0, 1.0, 0.85)
        } else if leo {
            col(0.0, 0.0, 0.0, 0.85)
        } else {
            pal.text2
        };
        if i as i32 != s().rename_idx {
            let mut lr = to_view(label_doc(i));
            let dots = tag_dots_width(e.tags);
            if dots > 0.0 {
                lr.right -= dots + 8.0;
            }
            b.SetColor(&main);
            text(rt, &e.label, &tf_row, lr, &bb);
            if dots > 0.0 {
                // etiquetas logo depois do nome
                draw_tag_dots(rt, b, (lr.left + text_width(&e.label, &tf_row) + 6.0).min(lr.right + 6.0), (lr.top + lr.bottom) / 2.0, e.tags, if e.sel { if active { pal.accent } else { pal.inactive_sel } } else { pal.content });
            }
        }
        b.SetColor(&second);
        if k.size {
            text(rt, &size_text(&e), &tf_row_r, rf(k.size_l, top, k.size_r - 14.0, bottom), &bb);
        }
        if k.kind {
            text(rt, &kind_name(&e), &tf_row, rf(k.kind_l, top, k.kind_r - 8.0, bottom), &bb);
        }
        if k.date {
            text(rt, &date_text(e.mtime), &tf_row, rf(k.date_l, top, k.date_r, bottom), &bb);
        }
        if k.created {
            text(rt, &date_text(e.ctime), &tf_row, rf(k.cr_l, top, k.cr_r, bottom), &bb);
        }
    }
    let rh = list_row_h();
    let mut y = last_bottom + dy;
    while y < c.bottom {
        if n % 2 == 1 {
            b.SetColor(&stripe);
            rt.FillRectangle(&rf(c.left, y, c.right, y + rh), b);
        }
        y += rh;
        n += 1;
    }
}

// ---- colunas
fn chevron(rt: &ID2D1RenderTarget, b: &ID2D1Brush, x: f32, cy: f32) {
    line(rt, b, x - 1.5, cy - 3.5, x + 2.0, cy, 1.4);
    line(rt, b, x + 2.0, cy, x - 1.5, cy + 3.5, 1.4);
}
/// Uma coluna. items: conteúdo; selected(j): destaque; active: azul (foco) ou cinza (caminho aberto).
pub unsafe fn draw_column(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush, x: f32, items: &[Entry], scroll: f32, selected: &dyn Fn(usize) -> bool, active: bool, skip_label: i32) {
    use col_lay::*;
    let c = content_rect();
    let bb = br(b);
    let tf_row = s().f.row.clone();
    for (j, e) in items.iter().enumerate() {
        let top = c.top + 4.0 + j as f32 * ROW_H - scroll;
        if top + ROW_H < c.top {
            continue;
        }
        if top > c.bottom {
            break;
        }
        let rr_ = rf(x + 6.0, top, x + col_w() - 6.0, top + ROW_H);
        let sel = selected(j);
        let blue = sel && active && s().win_active;
        if sel {
            fill_rr(rt, b, rr_, 5.0, if blue { pal.accent } else { pal.inactive_sel });
        }
        if active && j as i32 == s().drop_hi {
            stroke_rr(rt, b, inflate(rr_, -1.0), 5.0, pal.accent, 2.0);
        }
        let cy = top + ROW_H / 2.0;
        if s().col_icons {
            draw_entry_icon(rt, e, rf(x + 12.0, cy - ICON / 2.0, x + 12.0 + ICON, cy + ICON / 2.0), b);
        }
        let dots = tag_dots_width(e.tags);
        if j as i32 != skip_label {
            b.SetColor(&if blue { col(1.0, 1.0, 1.0, 1.0) } else { pal.text });
            text(rt, &e.label, &tf_row, rf(x + if s().col_icons { 35.0 } else { 14.0 }, top, x + col_w() - 22.0 - if dots > 0.0 { dots + 6.0 } else { 0.0 }, top + ROW_H), &bb);
        }
        if dots > 0.0 {
            draw_tag_dots(rt, b, x + col_w() - 24.0 - dots, cy, e.tags, if sel { if blue { pal.accent } else { pal.inactive_sel } } else { pal.content });
        }
        if e.dir {
            b.SetColor(&if blue { col(1.0, 1.0, 1.0, 0.9) } else { pal.text2 });
            chevron(rt, &bb, x + col_w() - 15.0, cy);
        }
    }
    b.SetColor(&pal.line); // divisória à direita
    rt.DrawLine(pt(x + col_w() - 0.5, c.top), pt(x + col_w() - 0.5, c.bottom), b, 1.0, None);
}
/// Prévia do arquivo selecionado: ícone grande, nome e informações.
pub unsafe fn draw_preview(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush, e: &Entry, area: RectF) {
    let w_ = area.right - area.left;
    let size = 170f32.min(w_ - 70.0);
    let (cx, top) = ((area.left + area.right) / 2.0, area.top + 30.0);
    draw_big_icon(rt, e, rf(cx - size / 2.0, top, cx + size / 2.0, top + size), b);
    let y = top + size + 16.0;
    let bb = br(b);
    let (pn, pi) = (s().f.preview_name.clone(), s().f.preview_info.clone());
    b.SetColor(&pal.text);
    text(rt, &e.label, &pn, rf(area.left + 16.0, y, area.right - 16.0, y + 40.0), &bb);
    let info = if e.dir {
        let d = drive_info(&e.path);
        if d.is_empty() {
            kind_name(e)
        } else {
            format!("{} · {d}", kind_name(e))
        }
    } else {
        format!("{} · {}", kind_name(e), size_text(e))
    };
    let date = format!("{}{}", tr("Modificado: "), date_text(e.mtime));
    b.SetColor(&pal.text2);
    text(rt, &info, &pi, rf(area.left + 12.0, y + 42.0, area.right - 12.0, y + 60.0), &bb);
    text(rt, &date, &pi, rf(area.left + 12.0, y + 60.0, area.right - 12.0, y + 78.0), &bb);
}
pub unsafe fn draw_columns_view(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush) {
    let c = content_rect();
    let trail = s().col_trail.clone();
    for (k, cl) in trail.iter().enumerate() {
        // colunas da esquerda: caminho aberto em cinza
        let open = cl.open.clone();
        let items = cl.items.clone();
        draw_column(rt, pal, b, col_x(k), &cl.items, cl.scroll, &|j| same_path(&items[j].path, &open), false, -1);
    }
    let x = active_col_x();
    let items = s().items.clone();
    let it2 = items.clone();
    draw_column(rt, pal, b, x, &items, s().scroll, &|j| it2[j].sel, true, s().rename_idx);
    let k = single_selected();
    let rx = x + col_lay::col_w();
    if k >= 0 && items[k as usize].dir {
        let kids = child_items(&items[k as usize].path);
        draw_column(rt, pal, b, rx, &kids, 0.0, &|_| false, false, -1);
    } else if k >= 0 {
        draw_preview(rt, pal, b, &items[k as usize], rf(rx, c.top, rx + col_lay::PREVIEW_W, c.bottom));
    }
}

// ---- Cover Flow (Leopard): fundo preto, a capa escolhida de frente no meio, as outras giradas ~70° para os lados
// (perspectiva de verdade: o efeito 3D do Direct2D), reflexo no chão que some, o nome e o tipo em branco embaixo.
pub fn cover_flow_h() -> f32 {
    if !s().cover_flow || s().view != View::List || s().tahoe || !crate::leopard_theme() {
        return 0.0;
    }
    let (_, h) = client_dip();
    170f32.max(((h - s().lay.toolbar_h - s().lay.footer_h) * 0.5).floor())
}
pub fn cover_flow_rect() -> RectF {
    let (sw, _) = client_dip();
    let t = top_h() - cover_flow_h();
    rf(s().lay.sidebar_w, t, sw, t + cover_flow_h())
}
pub unsafe fn draw_cover_flow(rt: &ID2D1RenderTarget, b: &ID2D1SolidColorBrush) {
    s().cf_hits.clear();
    let pr = cover_flow_rect();
    if pr.bottom - pr.top < 10.0 {
        return;
    }
    let Ok(dc) = rt.cast::<ID2D1DeviceContext>() else { return };
    let n = s().items.len() as i32;
    let f = if s().focus >= 0 && s().focus < n {
        s().focus
    } else if n > 0 {
        0
    } else {
        -1
    };
    let ph = pr.bottom - pr.top;
    let cx = (pr.left + pr.right) / 2.0;
    let sz = (ph * 0.52).floor();
    let floor_y = pr.top + ph * 0.1 + sz;
    let cover_x = |k: i32| if k == 0 { cx } else { cx + k.signum() as f32 * (sz * 0.62 + (k.abs() - 1) as f32 * sz * 0.2) };
    let mut order = Vec::new();
    if f >= 0 {
        let span = ((pr.right - pr.left) / 2.0 / (sz * 0.2)) as i32 + 2;
        for d in (1..=span).rev() {
            if f - d >= 0 {
                order.push(f - d);
            }
            if f + d < n {
                order.push(f + d);
            }
        }
        order.push(f);
    }
    // 1º as capas (desenho do ícone numa lista de comandos)
    let mut covers = Vec::new();
    for i in order {
        let k = i - f;
        let x = cover_x(k);
        if x + sz < pr.left || x - sz > pr.right {
            continue;
        }
        let Ok(cl) = dc.CreateCommandList() else { continue };
        let old = dc.GetTarget().ok();
        let mut old_t = Default::default();
        dc.GetTransform(&mut old_t);
        dc.SetTarget(&cl);
        dc.SetTransform(&mat::ident());
        let e = s().items[i as usize].clone();
        draw_entry_icon(rt, &e, rf(0.0, 0.0, sz, sz), b);
        dc.SetTarget(old.as_ref());
        dc.SetTransform(&old_t);
        let _ = cl.Close();
        covers.push((i, k, x, cl));
    }
    dc.PushAxisAlignedClip(&pr, D2D1_ANTIALIAS_MODE_ALIASED);
    if let Some(lb) = gradient(rt, &[(0.0, col(0.0, 0.0, 0.0, 1.0)), (1.0, col(0.1, 0.1, 0.11, 1.0))], pt(0.0, pr.top), pt(0.0, pr.bottom)) {
        dc.FillRectangle(&pr, &lb);
    }
    let fx = dc.CreateEffect(&CLSID_D2D13DPerspectiveTransform).ok();
    let mut old_t = Default::default();
    dc.GetTransform(&mut old_t);
    for (i, k, x, cl) in covers {
        let ang: f32 = if k == 0 {
            0.0
        } else if k < 0 {
            -70.0
        } else {
            70.0
        };
        let img: ID2D1Image = match (&fx, k != 0) {
            (Some(fx), true) => {
                fx.SetInput(0, &cl, true);
                let set_v3 = |p: u32, v: Vector3| fx.SetValue(p, D2D1_PROPERTY_TYPE_VECTOR3, std::slice::from_raw_parts(&v as *const _ as *const u8, 12));
                let _ = set_v3(D2D1_3DPERSPECTIVETRANSFORM_PROP_ROTATION.0 as u32, Vector3 { X: 0.0, Y: ang, Z: 0.0 });
                let _ = set_v3(D2D1_3DPERSPECTIVETRANSFORM_PROP_ROTATION_ORIGIN.0 as u32, Vector3 { X: sz / 2.0, Y: sz / 2.0, Z: 0.0 });
                let po = Vector2 { X: sz / 2.0, Y: sz / 2.0 };
                let _ = fx.SetValue(D2D1_3DPERSPECTIVETRANSFORM_PROP_PERSPECTIVE_ORIGIN.0 as u32, D2D1_PROPERTY_TYPE_VECTOR2, std::slice::from_raw_parts(&po as *const _ as *const u8, 8));
                let depth = sz * 1.6;
                let _ = fx.SetValue(D2D1_3DPERSPECTIVETRANSFORM_PROP_DEPTH.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &depth.to_le_bytes());
                match fx.GetOutput() {
                    Ok(o) => o,
                    Err(_) => cl.cast().unwrap(),
                }
            }
            _ => cl.cast().unwrap(),
        };
        let at = pt(x - sz / 2.0, floor_y - sz);
        dc.DrawImage(&img, Some(&at), None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        // reflexo: espelhado no chão, sumindo para baixo
        if let Some(lb) = gradient(rt, &[(0.0, col(1.0, 1.0, 1.0, 0.38)), (1.0, col(1.0, 1.0, 1.0, 0.0))], pt(0.0, floor_y), pt(0.0, floor_y + sz * 0.45)) {
            let lp = D2D1_LAYER_PARAMETERS1 {
                contentBounds: rf(pr.left, floor_y, pr.right, pr.bottom),
                geometricMask: std::mem::ManuallyDrop::new(None),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: mat::ident(),
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(Some(lb.cast().unwrap())),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            dc.PushLayer(&lp, None);
            let _ = std::mem::ManuallyDrop::into_inner(lp.opacityBrush);
            dc.SetTransform(&mat::mul(&mat::scale(1.0, -1.0, 0.0, floor_y), &old_t));
            dc.DrawImage(&img, Some(&at), None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            dc.SetTransform(&old_t);
            dc.PopLayer();
        }
        let w2 = if k == 0 { sz } else { sz * 0.34 };
        s().cf_hits.push((i, rf(x - w2 / 2.0, floor_y - sz, x + w2 / 2.0, floor_y)));
    }
    if f >= 0 {
        // nome e tipo da capa do meio
        let e = s().items[f as usize].clone();
        let (tfn, tfk) = (s().f.cf_name.clone(), s().f.cf_kind.clone());
        let ty = pr.bottom - 52.0;
        let bb = br(b);
        b.SetColor(&col(1.0, 1.0, 1.0, 0.95));
        text(rt, &e.label, &tfn, rf(pr.left + 20.0, ty, pr.right - 20.0, ty + 16.0), &bb);
        b.SetColor(&col(1.0, 1.0, 1.0, 0.55));
        text(rt, &kind_name(&e), &tfk, rf(pr.left + 20.0, ty + 15.0, pr.right - 20.0, ty + 30.0), &bb);
        // a barra de rolagem escura do Cover Flow (trilho cinza e o polegar claro)
        let bw = (pr.right - pr.left - 80.0).min(420.0);
        let (bl, by) = (cx - bw / 2.0, pr.bottom - 14.0);
        fill_rr(rt, b, rf(bl, by - 5.0, bl + bw, by + 5.0), 5.0, col(0.22, 0.22, 0.24, 1.0));
        stroke_rr(rt, b, rf(bl + 0.5, by - 4.5, bl + bw - 0.5, by + 4.5), 4.5, col(1.0, 1.0, 1.0, 0.25), 1.0);
        let tw = 30f32.max(bw / n.max(1) as f32 * 6.0);
        let tx = bl + (bw - tw) * if n > 1 { f as f32 / (n - 1) as f32 } else { 0.0 };
        fill_rr(rt, b, rf(tx, by - 4.0, tx + tw, by + 4.0), 4.0, col(0.62, 0.62, 0.64, 1.0));
    }
    dc.PopAxisAlignedClip();
}
pub fn cover_flow_click(p: Ponto) -> bool {
    if cover_flow_h() <= 0.0 || !inr(&cover_flow_rect(), p) {
        return false;
    }
    if let Some((i, _)) = s().cf_hits.iter().rev().find(|(_, r)| inr(r, p)).cloned() {
        crate::pasta::select_only(i);
        ensure_visible(i);
        crate::invalidate();
    }
    true
}

// ---- galeria
pub unsafe fn draw_gallery_view(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush) {
    let c = content_rect();
    let n = s().items.len() as i32;
    let f = if s().focus >= 0 && s().focus < n {
        s().focus
    } else if n == 0 {
        -1
    } else {
        0
    };
    let bb = br(b);
    if f >= 0 {
        // prévia grande
        let pv = to_view(gallery_preview_doc());
        let size = (pv.right - pv.left).min(pv.bottom - pv.top);
        let (cx, cy) = ((pv.left + pv.right) / 2.0, (pv.top + pv.bottom) / 2.0);
        let e = s().items[f as usize].clone();
        draw_big_icon(rt, &e, rf(cx - size / 2.0, cy - size / 2.0, cx + size / 2.0, cy + size / 2.0), b);
        let lr = to_view(label_doc(f as usize));
        let (pn, pi) = (s().f.preview_name.clone(), s().f.preview_info.clone());
        if f != s().rename_idx {
            b.SetColor(&pal.text);
            text(rt, &e.label, &pn, lr, &bb);
            let dots = tag_dots_width(e.tags);
            if dots > 0.0 {
                // etiquetas antes do nome centralizado
                let tw = text_width(&e.label, &pn).min(lr.right - lr.left);
                draw_tag_dots(rt, b, (lr.left + lr.right) / 2.0 - tw / 2.0 - dots - 6.0, lr.top + 10.0, e.tags, pal.content);
            }
        }
        let disco = drive_info(&e.path); // disco: o espaço (issue #60)
        let info = if !disco.is_empty() { disco } else { format!("{} · {}", if e.dir { kind_name(&e) } else { format!("{} · {}", kind_name(&e), size_text(&e)) }, date_text(e.mtime)) };
        b.SetColor(&pal.text2);
        text(rt, &info, &pi, rf(lr.left, lr.bottom + 2.0, lr.right, lr.bottom + 20.0), &bb);
    }
    // faixa de miniaturas
    let first = ((s().gallery_x / gal_lay::STEP) as i32 - 1).max(0);
    let last = (n - 1).min(first + ((c.right - c.left) / gal_lay::STEP) as i32 + 3);
    for i in first..=last {
        if i < 0 {
            continue;
        }
        let ir = to_view(icon_doc(i as usize));
        let e = s().items[i as usize].clone();
        if e.sel || i == s().drop_hi {
            stroke_rr(rt, b, inflate(ir, 4.0), 7.0, if e.sel && s().win_active { pal.accent } else { pal.inactive_sel }, 2.5);
        }
        draw_entry_icon(rt, &e, ir, b);
    }
}
pub unsafe fn draw_icon_grid(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush) {
    let (_, sh) = client_dip();
    let cols_ = columns();
    let ch = cell_h();
    let first_row = (((s().scroll - lay::GRID_PAD - if items_scene() { top_h() } else { 0.0 }) / ch) as i32).max(0);
    let last_row = ((s().scroll + sh) / ch) as i32 + 1;
    let tf_label = s().f.label.clone();
    let active = s().win_active;
    let n = s().items.len() as i32;
    let secoes = grid_secoes();
    let mut i = first_row * cols_;
    if secoes {
        // títulos das seções e todos os discos (são poucos)
        i = 0;
        let rs = primeiro_remoto();
        b.SetColor(&pal.text2);
        let tf_g = s().f.group.clone();
        for k in 0..2 {
            let t = tr(if k == 1 { "Locais Remotos" } else { "Locais" });
            let top = if k == 1 { cell_doc(rs).top - SECAO_H } else { lay::GRID_PAD };
            let r = to_view(rf(grid_left() + 6.0, top + 4.0, content_rect().right - 12.0, top + SECAO_H));
            text(rt, &t, &tf_g, r, &br(b));
        }
    }
    while i < n && (secoes || i < (last_row + 1) * cols_) {
        let e = s().items[i as usize].clone();
        let ir = to_view(icon_doc(i as usize));
        if e.sel || i == s().drop_hi {
            fill_rr(rt, b, inflate(ir, 5.0), 7.0, if i == s().drop_hi { col(pal.accent.r, pal.accent.g, pal.accent.b, 0.25) } else { pal.sel_icon });
        }
        draw_entry_icon(rt, &e, ir, b);
        if i == s().rename_idx {
            i += 1;
            continue;
        }
        let lr = to_view(label_doc(i as usize));
        if let Ok(tl) = app2d::dw().CreateTextLayout(&w(&e.label), &tf_label, lr.right - lr.left, lr.bottom - lr.top) {
            let mut m = DWRITE_TEXT_METRICS::default();
            let _ = tl.GetMetrics(&mut m);
            if e.sel {
                // nome dentro de uma "pílula" azul
                let h = m.height.min(lr.bottom - lr.top);
                let pill = rf(lr.left + m.left - 4.0, lr.top + m.top - 1.0, lr.left + m.left + m.width + 4.0, lr.top + m.top + h + 1.0);
                fill_rr(rt, b, pill, 4.0, if active { pal.accent } else { pal.inactive_sel });
                b.SetColor(&if active { col(1.0, 1.0, 1.0, 1.0) } else { pal.text });
            } else {
                b.SetColor(&pal.text);
            }
            rt.DrawTextLayout(pt(lr.left, lr.top), &tl, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
            if s().tag_view == VIEW_COMPUTER {
                // discos: o espaço livre embaixo do nome, em azul (issue #60)
                let info = drive_info_k(&e.path, true);
                if !info.is_empty() && m.lineCount == 1 {
                    let _ = tf_label.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                    b.SetColor(&pal.accent);
                    let y = lr.top + m.top + m.height + 1.0;
                    text(rt, &info, &tf_label, rf(lr.left, y, lr.right, y + m.height * 2.0 + 2.0), &br(b));
                }
            }
            let dots = tag_dots_width(e.tags);
            if dots > 0.0 {
                // etiquetas antes da primeira linha do nome
                let (mut x0, mut y0) = (0.0, 0.0);
                let mut hm = DWRITE_HIT_TEST_METRICS::default();
                let _ = tl.HitTestTextPosition(0, false, &mut x0, &mut y0, &mut hm);
                draw_tag_dots(rt, b, lr.left + x0 - dots - if e.sel { 7.0 } else { 3.0 }, lr.top + hm.top + hm.height / 2.0, e.tags, pal.content);
            }
        }
        i += 1;
    }
}
/// Desenha o conteúdo (grade ou lista) e o retângulo de seleção.
pub unsafe fn draw_items(rt: &ID2D1RenderTarget, pal: &Palette, b: &ID2D1SolidColorBrush) {
    let c = content_rect();
    let mut clip = c;
    if items_scene() {
        clip.top = 0.0;
    }
    rt.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_ALIASED); // barras sólidas: o conteúdo não passa por baixo (no Tahoe passa, desfocado)
    match s().view {
        View::List => draw_list_rows(rt, pal, b),
        View::Columns => draw_columns_view(rt, pal, b),
        View::Gallery => draw_gallery_view(rt, pal, b),
        View::Icons => draw_icon_grid(rt, pal, b),
    }
    if s().drag == Drag::Band {
        // retângulo de seleção
        let dy = c.top - s().scroll;
        let (a_, e) = (s().band_start, s().band_end);
        let bx = rf(a_.x.min(e.x), a_.y.min(e.y) + dy, a_.x.max(e.x), a_.y.max(e.y) + dy);
        b.SetColor(&col(pal.text.r, pal.text.g, pal.text.b, 0.1));
        rt.FillRectangle(&bx, b);
        b.SetColor(&col(pal.text.r, pal.text.g, pal.text.b, 0.35));
        rt.DrawRectangle(&bx, b, 1.0, None);
    }
    rt.PopAxisAlignedClip();
    if s().view == View::List && !items_scene() {
        draw_list_header(rt, pal, b);
    }
}
#[allow(unused)]
fn _uso(_: PCWSTR) {}
