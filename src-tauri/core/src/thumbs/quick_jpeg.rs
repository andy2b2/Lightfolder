//! A shortcut for making thumbnails of large JPEGs, such as camera photos.
//!
//! A JPEG stores its picture as 8 by 8 pixel squares. For each square it
//! stores the average colour first, then the detail. The averages alone are
//! the picture at an eighth of its size, which is all a thumbnail of a
//! camera photo needs. An ordinary JPEG reader, asked for an eighth-size
//! picture, still works out every value of the detail before throwing it
//! away. This module only steps over the detail, which takes about a third
//! of the time, and builds the small picture from the averages the same
//! way the ordinary reader (the `jpeg-decoder` library) does: the tests
//! check that both give the same pixels.
//!
//! Only the common, simple kind of JPEG is handled (what cameras and phones
//! write). For anything else, and at any sign of damage, the answer is
//! `None` and the caller opens the file the ordinary way.

/// How many bits of the stream are looked up in one step. Codes longer than
/// this are rare and take the slow path.
const FAST_BITS: u32 = 10;
/// How many bits are looked up at once when stepping over detail, where
/// one step can take in several codes.
const SEVERAL_BITS: u32 = 13;
/// Marks the "end of square" code in a detail table.
const END_OF_BLOCK: u8 = 255;
/// Marks a code that has no business in this kind of JPEG.
const INVALID: u8 = 254;
/// Zero bytes kept after the data, so that reading a little past the end
/// of damaged data stays inside the buffer. One square can use at most
/// 64 codes of 31 bits, which is under 256 bytes.
const PADDING: usize = 512;
/// The largest small picture this shortcut will build, in pixels. That is
/// a photo of 380 megapixels; anything larger goes the ordinary way, with
/// its limits on memory.
const MOST_PIXELS: u64 = 6_000_000;

/// A picture at an eighth of its size.
pub(crate) struct SmallPicture<'a> {
    pub width: u32,
    pub height: u32,
    /// One byte for each pixel if `grey`, otherwise three: red, green, blue.
    pub pixels: Vec<u8>,
    pub grey: bool,
    /// The camera's notes (EXIF), if the file has any. They say which way
    /// up the camera was held.
    pub exif: Option<&'a [u8]>,
}

/// Opens `jpeg` at an eighth of its size, or returns `None` if it is not a
/// JPEG of the simple kind, or is damaged.
///
/// Also `None` if the picture, at an eighth of its size, would be less than
/// `at_least` pixels on its long side: too small to be of use.
///
/// `scratch` is working room, about the size of the file. Its contents do
/// not matter before or after; handing the same one in for photo after
/// photo saves asking the system for that much fresh memory each time.
pub(crate) fn open_at_an_eighth<'a>(
    jpeg: &'a [u8],
    at_least: u32,
    scratch: &mut Vec<u8>,
) -> Option<SmallPicture<'a>> {
    let header = Header::read(jpeg)?;
    let (width, height) = (header.width.div_ceil(8), header.height.div_ceil(8));
    if width.max(height) < u64::from(at_least) || width * height > MOST_PIXELS {
        return None;
    }

    // Each part of the picture (brightness, and two of colour, or just
    // brightness for a grey picture) as a grid of its squares' averages.
    let mut planes: Vec<Vec<u8>> = header
        .parts
        .iter()
        .map(|part| vec![0u8; (part.stride * part.rows) as usize])
        .collect();
    scratch.clear();
    scratch.reserve(jpeg.len().saturating_sub(header.data_start) + PADDING);
    let mut position = header.data_start;
    let mut next_restart = 0u8;
    let mut mcu = 0u64;

    while mcu < header.mcus {
        // One stretch of data runs to the next restart mark, or to the end.
        let ended_by = remove_stuffing(jpeg, &mut position, scratch)?;
        let stretch_end = if header.restart_interval == 0 {
            header.mcus
        } else {
            header.mcus.min(mcu + header.restart_interval)
        };
        let mut bits = Reader::new(scratch);
        // Each average is stored as its difference from the one before.
        let mut running = [0i16; 3];
        while mcu < stretch_end {
            let (across, down) = (mcu % header.mcus_across, mcu / header.mcus_across);
            for block in &header.blocks {
                let part = &header.parts[block.part];
                let change = read_average(&mut bits, &header.tables[part.average_table])?;
                skip_detail(&mut bits, &header.tables[part.detail_table])?;
                let total = &mut running[block.part];
                *total = total.wrapping_add(change);
                let level = (i32::from(*total) * part.step + 1024) / 8;
                let place =
                    (down * part.down + block.y) * part.stride + across * part.across + block.x;
                planes[block.part][place as usize] = level.clamp(0, 255) as u8;
            }
            if bits.left < 0 {
                return None;
            }
            mcu += 1;
        }
        if mcu < header.mcus {
            if ended_by != 0xD0 + next_restart {
                return None;
            }
            next_restart = (next_restart + 1) & 7;
        }
    }

    let (width, height) = (width as usize, height as usize);
    let pixels = if planes.len() == 1 {
        // The grid is the picture.
        planes.swap_remove(0)
    } else {
        in_colour(&header, &planes, width, height)
    };
    Some(SmallPicture {
        width: width as u32,
        height: height as u32,
        pixels,
        grey: header.parts.len() == 1,
        exif: header.exif,
    })
}

/// Reads how much one square's average differs from the one before.
#[inline]
fn read_average(bits: &mut Reader, table: &Table) -> Option<i16> {
    bits.refill();
    let (length, size) = table.look_up(bits.buffer)?;
    bits.skip(length);
    let size = u32::from(size);
    // The difference has at most 11 bits.
    if size == 0 {
        return Some(0);
    }
    if size > 11 {
        return None;
    }
    let value = (bits.buffer >> (64 - size)) as i32;
    bits.skip(size);
    // The first bit tells a positive difference from a negative one.
    let change = if value < 1 << (size - 1) {
        value - (1 << size) + 1
    } else {
        value
    };
    Some(change as i16)
}

/// Steps over the detail of one square.
#[inline]
fn skip_detail(bits: &mut Reader, table: &Table) -> Option<()> {
    // A square has 64 values. The first is the average, already read.
    let mut values = 1u32;
    loop {
        bits.refill();
        // Several codes in one step, when they are short and all belong
        // to this square.
        let entry = table.several[(bits.buffer >> (64 - SEVERAL_BITS)) as usize];
        let covers = u32::from(entry >> 8);
        if entry != 0 && values + covers < 64 {
            bits.skip(u32::from(entry & 15));
            values += covers;
            if entry & ENDS_BLOCK != 0 {
                return Some(());
            }
            continue;
        }
        // One code.
        let (length, covers) = table.look_up(bits.buffer)?;
        bits.skip(length);
        if covers >= INVALID {
            return (covers == END_OF_BLOCK).then_some(());
        }
        values += u32::from(covers);
        if values >= 64 {
            return (values == 64).then_some(());
        }
    }
}

/// Builds the red, green and blue picture from the three grids. The colour
/// grids are often coarser than the brightness grid and are smoothed out to
/// its size first, in the same way as the `jpeg-decoder` library does.
fn in_colour(header: &Header, planes: &[Vec<u8>], width: usize, height: usize) -> Vec<u8> {
    let brightness = &header.parts[0];
    let colour = &header.parts[1];
    let (colour_width, colour_height) = (colour.width as usize, colour.height as usize);
    let colour_stride = colour.stride as usize;
    // The colour grids are half as fine across, or down, or both, or
    // neither. A picture one pixel wide or high has nothing to smooth.
    let half_across = brightness.across == 2 && width > 1;
    let half_down = brightness.down == 2 && height > 1;

    let mut lines = [
        vec![0u8; colour_width * 2 + 2],
        vec![0u8; colour_width * 2 + 2],
    ];
    let mut pixels = vec![0u8; width * height * 3];
    for (row, out) in pixels.chunks_exact_mut(width * 3).enumerate() {
        for (line, plane) in lines.iter_mut().zip(&planes[1..]) {
            let (near, far) = if half_down {
                let near = row / 2;
                // The nearer of the two rows counts three times as much as
                // the other, which is the row before for an even row and
                // the row after for an odd one.
                let far = if row % 2 == 0 {
                    near.saturating_sub(1)
                } else {
                    (near + 1).min(colour_height - 1)
                };
                (near, far)
            } else {
                (row, row)
            };
            let near = &plane[near * colour_stride..][..colour_width];
            let far = &plane[far * colour_stride..][..colour_width];
            match (half_across, half_down) {
                (false, false) => line[..colour_width].copy_from_slice(near),
                (true, false) => widen(near, line),
                (false, true) => {
                    for ((out, &near), &far) in line.iter_mut().zip(near).zip(far) {
                        *out = ((3 * u32::from(near) + u32::from(far) + 2) >> 2) as u8;
                    }
                }
                (true, true) => widen_between(near, far, line),
            }
        }
        let brightness = &planes[0][row * brightness.stride as usize..][..width];
        for (((out, &y), &cb), &cr) in out
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(brightness)
            .zip(&lines[0])
            .zip(&lines[1])
        {
            *out = rgb_from(y, cb, cr);
        }
    }
    pixels
}

/// Doubles a row's length, each new value three parts its nearest
/// neighbour and one part the next nearest.
fn widen(row: &[u8], out: &mut [u8]) {
    let last = row.len() - 1;
    if last == 0 {
        out[..2].fill(row[0]);
        return;
    }
    let value = |index: usize| u32::from(row[index]);
    out[0] = row[0];
    out[1] = ((value(0) * 3 + value(1) + 2) >> 2) as u8;
    for index in 1..last {
        let nearest = 3 * value(index) + 2;
        out[index * 2] = ((nearest + value(index - 1)) >> 2) as u8;
        out[index * 2 + 1] = ((nearest + value(index + 1)) >> 2) as u8;
    }
    out[last * 2] = ((value(last) * 3 + value(last - 1) + 2) >> 2) as u8;
    out[last * 2 + 1] = row[last];
}

/// The same across, after blending two rows three parts to one.
fn widen_between(near: &[u8], far: &[u8], out: &mut [u8]) {
    let blend = |index: usize| 3 * u32::from(near[index]) + u32::from(far[index]);
    if near.len() == 1 {
        out[..2].fill(((blend(0) + 2) >> 2) as u8);
        return;
    }
    let mut next = blend(0);
    out[0] = ((next + 2) >> 2) as u8;
    for index in 1..near.len() {
        let this = next;
        next = blend(index);
        out[index * 2 - 1] = ((3 * this + next + 8) >> 4) as u8;
        out[index * 2] = ((3 * next + this + 8) >> 4) as u8;
    }
    out[near.len() * 2 - 1] = ((next + 2) >> 2) as u8;
}

/// Red, green and blue from brightness and the two colour values JPEG
/// stores (the standard "BT.601" sums, in whole numbers scaled by 2^20).
#[inline]
fn rgb_from(y: u8, cb: u8, cr: u8) -> [u8; 3] {
    const UNIT: i32 = 1 << 20;
    // 1.402, 0.34414, 0.71414 and 1.772, times 2^20.
    const RED_FROM_CR: i32 = 1_470_104;
    const GREEN_FROM_CB: i32 = 360_857;
    const GREEN_FROM_CR: i32 = 748_830;
    const BLUE_FROM_CB: i32 = 1_858_077;
    let y = i32::from(y) * UNIT + UNIT / 2;
    let (cb, cr) = (i32::from(cb) - 128, i32::from(cr) - 128);
    let level = |sum: i32| (sum >> 20).clamp(0, 255) as u8;
    [
        level(y + RED_FROM_CR * cr),
        level(y - GREEN_FROM_CB * cb - GREEN_FROM_CR * cr),
        level(y + BLUE_FROM_CB * cb),
    ]
}

/// One of the picture's parts: brightness, or one of the two of colour.
struct Part {
    /// How many squares of this part each group has, across and down.
    across: u64,
    down: u64,
    /// The size of the part's grid of squares that the picture covers.
    width: u64,
    height: u64,
    /// The size of the grid as stored, which is rounded up to whole groups.
    stride: u64,
    rows: u64,
    /// What an average is multiplied by to give a brightness.
    step: i32,
    /// Which of `Header::tables` its averages and its detail use.
    average_table: usize,
    detail_table: usize,
}

/// One square of a group: which part it belongs to, and where in the group.
struct Block {
    part: usize,
    x: u64,
    y: u64,
}

/// What the start of the file says about the picture.
struct Header<'a> {
    /// Where the picture data begins.
    data_start: usize,
    width: u64,
    height: u64,
    /// How many groups of squares the picture has, and how many in a row.
    mcus: u64,
    mcus_across: u64,
    /// A restart mark comes after every this many groups. 0 means none.
    restart_interval: u64,
    parts: Vec<Part>,
    /// The squares of one group, in the order they are stored.
    blocks: Vec<Block>,
    /// Places 0 to 3 are for averages, 4 to 7 for detail.
    tables: Vec<Table>,
    exif: Option<&'a [u8]>,
}

impl<'a> Header<'a> {
    fn read(jpeg: &'a [u8]) -> Option<Header<'a>> {
        if jpeg.get(..2)? != [0xFF, 0xD8] {
            return None;
        }
        let mut position = 2;
        // The picture's width and height, and for each of its parts: its
        // name, how many squares a group has of it across and down, and
        // which quality table it uses.
        let mut frame: Option<(u64, u64)> = None;
        let mut components: Vec<(u8, u64, u64, usize)> = Vec::new();
        let mut tables: Vec<Option<Table>> = (0..8).map(|_| None).collect();
        let mut steps: [Option<i32>; 4] = [None; 4];
        let mut restart_interval = 0u64;
        let mut exif = None;

        loop {
            if *jpeg.get(position)? != 0xFF {
                return None;
            }
            let marker = *jpeg.get(position + 1)?;
            let length = usize::from(u16::from_be_bytes([
                *jpeg.get(position + 2)?,
                *jpeg.get(position + 3)?,
            ]));
            if length < 2 {
                return None;
            }
            let body = jpeg.get(position + 4..position + 2 + length)?;
            position += 2 + length;

            match marker {
                // The frame header of an ordinary JPEG. The other kinds
                // (0xC2 and up: progressive, lossless, arithmetic) are not
                // for this shortcut.
                0xC0 | 0xC1 => {
                    if frame.is_some() || body.len() < 6 || body[0] != 8 {
                        return None;
                    }
                    let height = u64::from(u16::from_be_bytes([body[1], body[2]]));
                    let width = u64::from(u16::from_be_bytes([body[3], body[4]]));
                    let count = usize::from(body[5]);
                    if width == 0 || height == 0 || body.len() != 6 + 3 * count {
                        return None;
                    }
                    components = body[6..]
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|part| {
                            let (across, down) = (u64::from(part[1] >> 4), u64::from(part[1] & 15));
                            (part[0], across, down, usize::from(part[2]))
                        })
                        .collect();
                    frame = Some((width, height));
                }
                // Code tables.
                0xC4 => {
                    let mut rest = body;
                    while !rest.is_empty() {
                        let (class, slot) = (rest[0] >> 4, usize::from(rest[0] & 15));
                        if class > 1 || slot > 3 {
                            return None;
                        }
                        let counts: &[u8; 16] = rest.get(1..17)?.try_into().ok()?;
                        let total: usize = counts.iter().map(|&count| usize::from(count)).sum();
                        let symbols = rest.get(17..17 + total)?;
                        tables[usize::from(class) * 4 + slot] =
                            Some(Table::build(counts, symbols, class == 1)?);
                        rest = &rest[17 + total..];
                    }
                }
                // Quality tables. Only each one's first number matters
                // here: the step between levels of the averages.
                0xDB => {
                    let mut rest = body;
                    while !rest.is_empty() {
                        let (wide, slot) = (rest[0] >> 4, usize::from(rest[0] & 15));
                        if wide > 1 || slot > 3 {
                            return None;
                        }
                        let size = if wide == 1 { 128 } else { 64 };
                        let table = rest.get(1..1 + size)?;
                        if table
                            .chunks_exact(size / 64)
                            .any(|step| step.iter().all(|&byte| byte == 0))
                        {
                            return None;
                        }
                        steps[slot] = Some(if wide == 1 {
                            i32::from(u16::from_be_bytes([table[0], table[1]]))
                        } else {
                            i32::from(table[0])
                        });
                        rest = &rest[1 + size..];
                    }
                }
                0xDD => {
                    if body.len() != 2 {
                        return None;
                    }
                    restart_interval = u64::from(u16::from_be_bytes([body[0], body[1]]));
                }
                // The camera's notes. If there are several, the last counts.
                0xE1 => {
                    if let Some(notes) = body.strip_prefix(b"Exif\0\0") {
                        exif = Some(notes);
                    }
                }
                // The start of the picture data.
                0xDA => {
                    let (width, height) = frame?;
                    // All the picture in one pass, its parts in the usual order.
                    if body.len() != 4 + 2 * components.len()
                        || usize::from(body[0]) != components.len()
                        || body[body.len() - 3..] != [0, 63, 0]
                    {
                        return None;
                    }
                    // Either grey, or brightness and two of colour, named
                    // 1, 2 and 3, with the colour stored at the same
                    // fineness as the brightness or at half of it.
                    let (across, down) = match components.as_slice() {
                        [(_, 1, 1, _)] => (1, 1),
                        [
                            (1, across @ 1..=2, down @ 1..=2, _),
                            (2, 1, 1, _),
                            (3, 1, 1, _),
                        ] => (*across, *down),
                        _ => return None,
                    };
                    let mcus_across = width.div_ceil(8 * across);
                    let mcus_down = height.div_ceil(8 * down);
                    let mut parts = Vec::new();
                    let mut blocks = Vec::new();
                    for (index, (part, chosen)) in components
                        .iter()
                        .zip(body[1..].as_chunks::<2>().0)
                        .enumerate()
                    {
                        let &(name, part_across, part_down, step) = part;
                        if chosen[0] != name {
                            return None;
                        }
                        let average_table = usize::from(chosen[1] >> 4);
                        let detail_table = 4 + usize::from(chosen[1] & 15);
                        if average_table > 3 || detail_table > 7 {
                            return None;
                        }
                        if tables[average_table].is_none() || tables[detail_table].is_none() {
                            return None;
                        }
                        parts.push(Part {
                            across: part_across,
                            down: part_down,
                            width: (width * part_across).div_ceil(8 * across),
                            height: (height * part_down).div_ceil(8 * down),
                            stride: mcus_across * part_across,
                            rows: mcus_down * part_down,
                            step: (*steps.get(step)?)?,
                            average_table,
                            detail_table,
                        });
                        for y in 0..part_down {
                            for x in 0..part_across {
                                blocks.push(Block { part: index, x, y });
                            }
                        }
                    }
                    return Some(Header {
                        data_start: position,
                        width,
                        height,
                        mcus: mcus_across * mcus_down,
                        mcus_across,
                        restart_interval,
                        parts,
                        blocks,
                        // A table the picture does not use stands in for
                        // any that the file does not have.
                        tables: tables
                            .into_iter()
                            .map(|table| table.unwrap_or_else(Table::empty))
                            .collect(),
                        exif,
                    });
                }
                // Other frame kinds, marks that carry no length, and a
                // picture whose height is given later.
                0xC2..=0xCF | 0xD0..=0xD9 | 0xDC | 0x00 | 0x01 | 0xFF => return None,
                // Notes, colour profiles and the like.
                _ => {}
            }
        }
    }
}

/// One of the file's code tables (a "Huffman table"), which say what each
/// pattern of bits stands for.
struct Table {
    /// True for a detail table, false for an averages table.
    detail: bool,
    /// For the next `FAST_BITS` bits of the stream: a length in the low
    /// byte and a meaning in the high byte, as `look_up` returns them.
    /// 0 for a code longer than `FAST_BITS`.
    fast: Vec<u16>,
    /// For each code length: the largest code of that length plus one, or 0.
    past_largest: [u32; 17],
    /// For each code length: the place in `symbols` of its first code, less
    /// that code.
    offset: [i32; 17],
    symbols: Vec<u8>,
    /// For a detail table, for the next `SEVERAL_BITS` bits of the stream:
    /// as many whole codes, with the bits that follow them, as fit. The low
    /// four bits say how many bits they take, bit 4 (`ENDS_BLOCK`) whether
    /// the last one is the end-of-square code, and the high byte how many
    /// of the square's values they account for. 0 if not even one fits.
    several: Vec<u16>,
}

const ENDS_BLOCK: u16 = 1 << 4;

impl Table {
    fn empty() -> Table {
        Table {
            detail: false,
            fast: vec![0; 1 << FAST_BITS],
            past_largest: [0; 17],
            offset: [0; 17],
            symbols: Vec::new(),
            several: vec![0; 1 << SEVERAL_BITS],
        }
    }

    fn build(counts: &[u8; 16], symbols: &[u8], detail: bool) -> Option<Table> {
        let mut table = Table::empty();
        table.detail = detail;
        table.symbols = symbols.to_vec();
        let mut code = 0u32;
        let mut index = 0usize;
        for length in 1..=16u32 {
            let count = u32::from(counts[length as usize - 1]);
            table.offset[length as usize] = index as i32 - code as i32;
            for _ in 0..count {
                if code >= 1 << length {
                    return None;
                }
                let symbol = symbols[index];
                if length <= FAST_BITS {
                    let (in_all, meaning) = table.read_as(length, symbol);
                    let entry = (u16::from(meaning) << 8) | in_all as u16;
                    let first = (code << (FAST_BITS - length)) as usize;
                    let last = first + (1 << (FAST_BITS - length));
                    table.fast[first..last].fill(entry);
                }
                code += 1;
                index += 1;
            }
            table.past_largest[length as usize] = if count > 0 { code } else { 0 };
            code <<= 1;
        }
        if detail {
            table.look_ahead();
        }
        Some(table)
    }

    /// Fills in `several`.
    fn look_ahead(&mut self) {
        for start in 0..1u64 << SEVERAL_BITS {
            let mut buffer = start << (64 - SEVERAL_BITS);
            let (mut used, mut covers, mut ends) = (0u32, 0u32, false);
            // Only codes short enough for the fast table are looked for.
            loop {
                let entry = self.fast[(buffer >> (64 - FAST_BITS)) as usize];
                let (length, meaning) = (u32::from(entry & 0xFF), (entry >> 8) as u8);
                if entry == 0 || used + length > SEVERAL_BITS || meaning == INVALID {
                    break;
                }
                if meaning == END_OF_BLOCK {
                    used += length;
                    ends = true;
                    break;
                }
                if covers + u32::from(meaning) > 63 {
                    break;
                }
                used += length;
                covers += u32::from(meaning);
                buffer <<= length;
            }
            if used > 0 {
                let ends = if ends { ENDS_BLOCK } else { 0 };
                self.several[start as usize] = ((covers as u16) << 8) | ends | used as u16;
            }
        }
    }

    /// What `look_up` says for a code of this length that stands for
    /// `symbol`.
    fn read_as(&self, length: u32, symbol: u8) -> (u32, u8) {
        if !self.detail {
            return (length, symbol);
        }
        // A detail code packs two numbers: how many zero values come
        // first, and how many bits follow the code.
        let (zeros, bits) = (symbol >> 4, symbol & 15);
        let meaning = match (zeros, bits) {
            (0, 0) => END_OF_BLOCK,
            // Sixteen zeros.
            (15, 0) => 16,
            // These belong to another kind of JPEG.
            (_, 0) => INVALID,
            _ => zeros + 1,
        };
        (length + u32::from(bits), meaning)
    }

    /// Reads the code at the front of `buffer`.
    ///
    /// In an averages table the answer is the code's length and how many
    /// bits follow it. In a detail table, where the bits that follow are
    /// only stepped over, it is the length of the code and those bits
    /// together, and how many of the square's 64 values that accounts for
    /// (or `END_OF_BLOCK`, or `INVALID`).
    #[inline]
    fn look_up(&self, buffer: u64) -> Option<(u32, u8)> {
        let entry = self.fast[(buffer >> (64 - FAST_BITS)) as usize];
        if entry != 0 {
            return Some((u32::from(entry & 0xFF), (entry >> 8) as u8));
        }
        self.look_up_long(buffer)
    }

    #[cold]
    fn look_up_long(&self, buffer: u64) -> Option<(u32, u8)> {
        for length in FAST_BITS + 1..=16 {
            let code = (buffer >> (64 - length)) as u32;
            if code < self.past_largest[length as usize] {
                let index = self.offset[length as usize] + code as i32;
                let symbol = *self.symbols.get(usize::try_from(index).ok()?)?;
                return Some(self.read_as(length, symbol));
            }
        }
        None
    }
}

/// Reads bits from data that has had its stuffing removed.
struct Reader<'a> {
    data: &'a [u8],
    position: usize,
    /// The next bits of the stream, starting at the top.
    buffer: u64,
    /// How many bits of `buffer` are in use.
    held: u32,
    /// How many bits of real data have not been used yet. Below zero means
    /// the data ran out, which makes it damaged.
    left: i64,
}

impl<'a> Reader<'a> {
    /// `data` must end with `PADDING` zero bytes that are not part of it.
    fn new(data: &'a [u8]) -> Reader<'a> {
        Reader {
            data,
            position: 0,
            buffer: 0,
            held: 0,
            left: (data.len() - PADDING) as i64 * 8,
        }
    }

    /// Tops the buffer up to at least 56 bits.
    #[inline]
    fn refill(&mut self) {
        if self.held >= 32 {
            return;
        }
        if let Some(next) = self.data.get(self.position..self.position + 8) {
            let word = u64::from_be_bytes(next.try_into().expect("eight bytes"));
            self.buffer |= word >> self.held;
            let whole_bytes = (63 - self.held) >> 3;
            self.position += whole_bytes as usize;
            self.held += whole_bytes * 8;
        }
    }

    #[inline]
    fn skip(&mut self, bits: u32) {
        self.buffer <<= bits;
        self.held = self.held.saturating_sub(bits);
        self.left -= i64::from(bits);
    }
}

/// Copies picture data from `position` up to the next mark into `clean`,
/// without the zero bytes that follow every byte of all ones, and with
/// `PADDING` zero bytes after it. Leaves `position` after the mark and
/// returns the mark.
fn remove_stuffing(jpeg: &[u8], position: &mut usize, clean: &mut Vec<u8>) -> Option<u8> {
    clean.clear();
    let mut rest = jpeg.get(*position..)?;
    let mark = loop {
        let Some(ones) = memchr::memchr(0xFF, rest) else {
            // The file ends without an end mark. Whatever is there is used.
            clean.extend_from_slice(rest);
            rest = &[];
            break 0xD9;
        };
        clean.extend_from_slice(&rest[..ones]);
        let after = *rest.get(ones + 1)?;
        rest = &rest[ones + 2..];
        if after == 0 {
            clean.push(0xFF);
        } else {
            break after;
        }
    };
    *position = jpeg.len() - rest.len();
    clean.resize(clean.len() + PADDING, 0);
    Some(mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(jpeg: &[u8], at_least: u32) -> Option<SmallPicture<'_>> {
        open_at_an_eighth(jpeg, at_least, &mut Vec::new())
    }

    /// What the ordinary JPEG reader makes of a file at an eighth of its
    /// size: width, height, and the pixels.
    fn ordinary(jpeg: &[u8]) -> (u32, u32, Vec<u8>) {
        let mut decoder = jpeg_decoder::Decoder::new(jpeg);
        let (width, height) = decoder.scale(1, 1).expect("the file's header can be read");
        let pixels = decoder.decode().expect("the file can be read");
        (u32::from(width), u32::from(height), pixels)
    }

    fn quick(jpeg: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
        open(jpeg, 0).map(|small| (small.width, small.height, small.pixels))
    }

    macro_rules! file {
        ($name:literal) => {
            (
                $name,
                include_bytes!(concat!("../../assets/jpeg/", $name)) as &[u8],
            )
        };
    }

    /// Small JPEGs written by another program (libjpeg-turbo's `cjpeg`), one
    /// for each way of storing a picture that the shortcut handles: every
    /// usual arrangement of colour detail, grey, restart marks, the file's
    /// own code tables, the best and worst quality, and tiny sizes.
    const HANDLED: &[(&str, &[u8])] = &[
        file!("full-colour.jpg"),
        file!("half-colour-across.jpg"),
        file!("half-colour-down.jpg"),
        file!("quarter-colour.jpg"),
        file!("grey.jpg"),
        file!("restart-every-row.jpg"),
        file!("restart-every-3.jpg"),
        file!("grey-restart-every-5.jpg"),
        file!("own-code-tables.jpg"),
        file!("best-quality.jpg"),
        file!("worst-quality.jpg"),
        file!("small.jpg"),
        file!("one-pixel.jpg"),
        file!("wide.jpg"),
        file!("tall.jpg"),
    ];

    /// Kinds of JPEG the shortcut leaves to the ordinary reader: stored in
    /// several passes, packed another way, made for printing (four inks),
    /// and with an unusual arrangement of colour detail.
    const LEFT_ALONE: &[(&str, &[u8])] = &[
        file!("progressive.jpg"),
        file!("arithmetic.jpg"),
        file!("for-print.jpg"),
        file!("quarter-colour-across.jpg"),
    ];

    #[test]
    fn the_small_picture_is_what_the_ordinary_reader_gives() {
        for (name, file) in HANDLED {
            let quick = quick(file).unwrap_or_else(|| panic!("{name} was not handled"));
            let ordinary = ordinary(file);
            assert_eq!(
                (quick.0, quick.1),
                (ordinary.0, ordinary.1),
                "{name}: the size"
            );
            assert_eq!(quick.2.len(), ordinary.2.len(), "{name}");
            let furthest_apart = quick
                .2
                .iter()
                .zip(&ordinary.2)
                .map(|(quick, ordinary)| quick.abs_diff(*ordinary))
                .max()
                .unwrap();
            // On most processors the ordinary reader works out colours 8
            // pixels at a time with coarser sums than it uses for the
            // pixels left over at the end of a row, and can be a level or
            // two out. Rows under 16 pixels, and grey pictures, are exact.
            let allowed = if quick.0 >= 16 && quick.2.len() > (quick.0 * quick.1) as usize {
                2
            } else {
                0
            };
            assert!(
                furthest_apart <= allowed,
                "{name}: a pixel differs by {furthest_apart}"
            );
        }
    }

    #[test]
    fn grey_and_colour_are_told_apart() {
        let grey = open(HANDLED[4].1, 0).unwrap();
        assert!(grey.grey);
        assert_eq!(grey.pixels.len(), (grey.width * grey.height) as usize);
        let colour = open(HANDLED[0].1, 0).unwrap();
        assert!(!colour.grey);
        assert_eq!(
            colour.pixels.len(),
            (colour.width * colour.height * 3) as usize
        );
    }

    #[test]
    fn the_cameras_notes_are_found() {
        let (_, plain) = HANDLED[0];
        assert!(open(plain, 0).unwrap().exif.is_none());

        let mut with_notes = plain[..2].to_vec();
        with_notes.extend_from_slice(&[0xFF, 0xE1, 0, 12]);
        with_notes.extend_from_slice(b"Exif\0\0II*\0");
        with_notes.extend_from_slice(&plain[2..]);
        assert_eq!(open(&with_notes, 0).unwrap().exif, Some(&b"II*\0"[..]));
    }

    #[test]
    fn other_kinds_of_jpeg_and_other_files_are_left_alone() {
        for (name, file) in LEFT_ALONE {
            assert!(quick(file).is_none(), "{name}");
            // They are sound files, which the ordinary reader can open.
            if *name != "arithmetic.jpg" {
                ordinary(file);
            }
        }
        assert!(quick(b"").is_none());
        assert!(quick(b"\xFF\xD8").is_none());
        assert!(quick(b"not a picture at all").is_none());
    }

    #[test]
    fn pictures_too_small_to_be_worth_it_are_left_alone() {
        // 101 by 67 pixels: 13 by 9 at an eighth.
        let (_, file) = HANDLED[0];
        assert!(open(file, 13).is_some());
        assert!(open(file, 14).is_none());
    }

    #[test]
    fn a_file_cut_short_is_left_alone() {
        for (name, file) in HANDLED {
            let data_start = Header::read(file).unwrap().data_start;
            // Cut anywhere in the headers, or in the first half of the
            // picture data. (A cut in the last few bytes can leave every
            // square complete.)
            let last_cut = data_start + (file.len() - data_start) / 2;
            for cut in (0..last_cut).step_by(7) {
                assert!(quick(&file[..cut]).is_none(), "{name} cut to {cut} bytes");
            }
        }
    }

    #[test]
    fn damaged_files_never_make_it_crash() {
        // A small, repeatable random number generator.
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut random = move |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % limit as u64) as usize
        };
        for (_, file) in HANDLED.iter().chain(LEFT_ALONE) {
            for _ in 0..1500 {
                let mut damaged = file.to_vec();
                for _ in 0..1 + random(3) {
                    let place = random(damaged.len());
                    damaged[place] = random(256) as u8;
                }
                if let Some(small) = open(&damaged, 0) {
                    let bytes = if small.grey { 1 } else { 3 };
                    assert_eq!(
                        small.pixels.len(),
                        (small.width * small.height * bytes) as usize
                    );
                }
            }
        }
    }

    #[test]
    fn the_colour_sums_use_the_same_numbers_as_the_ordinary_reader() {
        // `jpeg-decoder` works its numbers out this way, in single precision.
        let scaled = |factor: f32| (factor * (1 << 20) as f32 + 0.5) as i32;
        let ordinary = |y: u8, cb: u8, cr: u8| {
            let y = i32::from(y) * (1 << 20) + (1 << 19);
            let (cb, cr) = (i32::from(cb) - 128, i32::from(cr) - 128);
            let level = |sum: i32| (sum >> 20).clamp(0, 255) as u8;
            [
                level(y + scaled(1.40200) * cr),
                level(y - scaled(0.34414) * cb - scaled(0.71414) * cr),
                level(y + scaled(1.77200) * cb),
            ]
        };
        for y in (0..=255).step_by(5) {
            for cb in (0..=255).step_by(3) {
                for cr in (0..=255).step_by(3) {
                    assert_eq!(rgb_from(y, cb, cr), ordinary(y, cb, cr), "{y} {cb} {cr}");
                }
            }
        }
    }
}
