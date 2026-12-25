//! Terrain meshes on their way to the card. Copying them there and noting it for the card took
//! most of what loading cost the game thread, and making the buffers they go to stalled it for
//! up to 10 ms at a time, so a thread does all of that. The game thread chooses each section's
//! place and, a frame or two later, is handed the commands that fill it; with those it puts the
//! new meshes in the old ones' stead, all of a column at once.
//!
//! A place is not used again before the section that had it is out of the picture, and a buffer
//! is not grown while anything is on its way to it.
use super::*;
use chunk_pages::{Allocation, NewPage};
use std::{collections::VecDeque, sync::mpsc, thread::JoinHandle};
use web_time::Instant;

/// How many columns may be here at once. More wait with the meshing workers.
const MOST: usize = 192;
/// About how many bytes are sent on their way in one go.
const BATCH_BYTES: usize = 6 << 20;
/// The water's buffer is made larger when it is this full, in eighths, so that the larger one
/// is there before it is needed.
const FULL: u64 = 7;

/// Bytes for a place in a buffer.
struct Copy {
    buffer: wgpu::Buffer,
    at: u64,
}

/// Where a section goes.
struct Place {
    storage: Option<Allocation>,
    /// For the vertices, the origin and the indices.
    chunk: Option<[Copy; 3]>,
    /// The water's first vertex and room.
    water: Option<(u32, u32)>,
    water_copies: Option<(Copy, Option<Copy>)>,
}

struct Column {
    key: ChunkPos,
    /// Its number among all that were sent.
    number: u64,
    sections: Vec<crate::mesh::MeshedSection>,
    places: Vec<Place>,
}

enum Order {
    Load(Vec<Column>),
    Page,
    Water { vertices: u64, indices: Option<u64> },
}

enum Made {
    Loaded(Vec<Column>, wgpu::CommandBuffer),
    Page(NewPage),
    Water(wgpu::Buffer, Option<wgpu::Buffer>),
}

/// The thread, and what it is at.
struct Loader {
    orders: Option<mpsc::Sender<Order>>,
    made: mpsc::Receiver<Made>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.orders.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
pub(super) struct Arrivals {
    loader: Option<Loader>,
    waiting: VecDeque<(ChunkPos, Vec<crate::mesh::MeshedSection>)>,
    /// Batches sent and not yet back, and those back and not yet shown.
    out: usize,
    back: VecDeque<Column>,
    commands: Vec<wgpu::CommandBuffer>,
    number: u64,
    /// Columns let go while they were on their way: those up to this number are not to be shown.
    gone: BTreeMap<ChunkPos, u64>,
    /// Everything up to this number was sent to a world since left.
    left: u64,
    page: Option<NewPage>,
    page_asked: bool,
    water: Option<(wgpu::Buffer, Option<wgpu::Buffer>)>,
    water_asked: bool,
}

/// What a section's bytes are, as they lie on the card.
fn bytes_of(section: &crate::mesh::MeshedSection) -> [&[u8]; 5] {
    let packed = &section.prepared.packed;
    let water = &section.prepared.water.mesh;
    [
        bytemuck::cast_slice(&packed.vertices),
        bytemuck::cast_slice(&packed.origin),
        packed.indices.bytes(),
        bytemuck::cast_slice(&water.vertices),
        bytemuck::cast_slice(&water.indices),
    ]
}

/// Copies are of whole words.
fn words(bytes: usize) -> u64 {
    (bytes as u64).next_multiple_of(4)
}

fn load(device: &wgpu::Device, columns: &mut [Column]) -> wgpu::CommandBuffer {
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut parts = Vec::new();
    let mut size = 0;
    for column in &*columns {
        for (section, place) in column.sections.iter().zip(&column.places) {
            let [vertices, origin, indices, water, water_indices] = bytes_of(section);
            let mut part = |bytes, to| {
                parts.push((bytes, to, size));
                size += words(<[u8]>::len(bytes));
            };
            if let Some([a, b, c]) = &place.chunk {
                part(vertices, a);
                part(origin, b);
                part(indices, c);
            }
            if let Some((a, b)) = &place.water_copies {
                part(water, a);
                if let Some(b) = b {
                    part(water_indices, b);
                }
            }
        }
    }
    if size > 0 {
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Terrain on its way"),
            size,
            usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::MAP_WRITE,
            mapped_at_creation: true,
        });
        {
            let mut mapped = staging
                .slice(..)
                .get_mapped_range_mut()
                .expect("the buffer was made mapped");
            for &(bytes, _, at) in &parts {
                let at = at as usize;
                mapped.slice(at..at + bytes.len()).copy_from_slice(bytes);
            }
        }
        staging.unmap();
        for (bytes, to, at) in parts {
            if !bytes.is_empty() {
                encoder.copy_buffer_to_buffer(&staging, at, &to.buffer, to.at, words(bytes.len()));
            }
        }
    }
    // Only the shader packs of debug builds read these again.
    #[cfg(not(debug_assertions))]
    for section in columns.iter_mut().flat_map(|column| &mut column.sections) {
        section.prepared.packed.vertices = Vec::new();
    }
    #[cfg(debug_assertions)]
    let _ = columns;
    encoder.finish()
}

impl Loader {
    fn new(device: &wgpu::Device) -> Option<Self> {
        let (orders, inbox) = mpsc::channel::<Order>();
        let (outbox, made) = mpsc::channel();
        let device = device.clone();
        let thread = std::thread::Builder::new()
            .name("chunk-upload".into())
            .spawn(move || {
                for order in inbox {
                    let made = match order {
                        Order::Load(mut columns) => {
                            let commands = load(&device, &mut columns);
                            Made::Loaded(columns, commands)
                        }
                        Order::Page => Made::Page(NewPage::new(&device)),
                        Order::Water { vertices, indices } => {
                            let (vertices, indices) = water_buffers(&device, vertices, indices);
                            Made::Water(vertices, indices)
                        }
                    };
                    if outbox.send(made).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            orders: Some(orders),
            made,
            thread: Some(thread),
        })
    }
    fn order(&self, order: Order) -> bool {
        (self.orders.as_ref()).is_some_and(|orders| orders.send(order).is_ok())
    }
}

/// The buffers of all water: its vertices, and its indices where they are kept on the card.
pub(super) fn water_buffers(
    device: &wgpu::Device,
    vertices: u64,
    indices: Option<u64>,
) -> (wgpu::Buffer, Option<wgpu::Buffer>) {
    let make = |label, size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: usage | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    };
    (
        make(
            "Persistent water vertices",
            vertices,
            wgpu::BufferUsages::VERTEX,
        ),
        indices.map(|size| make("Persistent water indices", size, wgpu::BufferUsages::INDEX)),
    )
}

impl Arrivals {
    /// Whether nothing is waiting or on its way.
    fn idle(&self) -> bool {
        self.waiting.is_empty() && self.out == 0 && self.back.is_empty()
    }

    fn take(&mut self, made: Made) {
        match made {
            Made::Loaded(columns, commands) => {
                self.out -= 1;
                self.back.extend(columns);
                self.commands.push(commands);
            }
            Made::Page(page) => {
                self.page_asked = false;
                self.page = Some(page);
            }
            Made::Water(vertices, indices) => {
                self.water_asked = false;
                self.water = Some((vertices, indices));
            }
        }
    }

    fn collect(&mut self) {
        while let Some(made) = (self.loader.as_ref()).and_then(|l| l.made.try_recv().ok()) {
            self.take(made);
        }
    }

    /// A column has left the world: what is on its way to it is not to be shown.
    pub(super) fn forget(&mut self, key: ChunkPos) {
        self.waiting.retain(|(waiting, _)| *waiting != key);
        if self.out > 0 || !self.back.is_empty() {
            self.gone.insert(key, self.number);
        }
    }

    /// The world was left.
    pub(super) fn clear(&mut self) {
        self.waiting.clear();
        self.back.clear();
        self.commands.clear();
        self.gone.clear();
        self.left = self.number;
        self.water = None;
    }
}

impl Renderer {
    /// Whether meshes can be given to `send_sections`: not on OpenGL, which has one thread, and
    /// not in the browser.
    fn loads_aside(&mut self) -> bool {
        if !self.batched || cfg!(target_arch = "wasm32") {
            return false;
        }
        if self.arrivals.loader.is_none() {
            self.arrivals.loader = Loader::new(&self.device);
        }
        self.arrivals.loader.is_some()
    }

    /// How many more columns can be sent just now.
    pub fn room(&self) -> usize {
        let arrivals = &self.arrivals;
        MOST.saturating_sub(arrivals.waiting.len() + arrivals.back.len())
    }

    /// `replace_sections`, in a frame or two, without holding this one up.
    pub fn send_sections(&mut self, key: ChunkPos, sections: Vec<crate::mesh::MeshedSection>) {
        if self.loads_aside() {
            self.arrivals.waiting.push_back((key, sections));
        } else {
            self.replace_sections(key, sections);
        }
    }

    /// Shows the columns that have come, for as long as `budget` and one at least, and sends
    /// more on their way.
    pub fn move_arrivals(&mut self, budget: Duration) {
        if self.arrivals.loader.is_none() {
            return;
        }
        let started = Instant::now();
        self.arrivals.collect();
        // The commands of all that is back go before any frame that shows them.
        self.flush_arrivals();
        while let Some(column) = self.arrivals.back.pop_front() {
            self.show_column(column);
            if started.elapsed() >= budget {
                break;
            }
        }
        if self.arrivals.out == 0 && self.arrivals.back.is_empty() {
            self.arrivals.gone.clear();
            self.change_water_buffers();
        }
        self.send_waiting(started, budget);
    }

    /// Has everything on its way arrive now.
    pub(super) fn finish_arrivals(&mut self) {
        while !self.arrivals.idle() {
            self.move_arrivals(Duration::from_secs(1));
            let made = (self.arrivals.loader.as_ref()).and_then(|loader| {
                (self.arrivals.out > 0 || self.arrivals.page_asked || self.arrivals.water_asked)
                    .then(|| loader.made.recv().ok())
                    .flatten()
            });
            if let Some(made) = made {
                self.arrivals.take(made);
            }
            let dead = |loader: &Loader| {
                (loader.thread.as_ref()).is_none_or(|thread| thread.is_finished())
            };
            if self.arrivals.loader.as_ref().is_none_or(dead) {
                eprintln!("The chunk upload thread stopped; some land is not drawn");
                self.arrivals = Arrivals::default();
            }
        }
    }

    fn flush_arrivals(&mut self) {
        if !self.arrivals.commands.is_empty() {
            self.queue.submit(self.arrivals.commands.drain(..));
        }
    }

    fn show_column(&mut self, column: Column) {
        let Column {
            key,
            number,
            sections,
            places,
        } = column;
        if number <= self.arrivals.left {
            return;
        }
        if (self.arrivals.gone.get(&key)).is_some_and(|&gone| number <= gone) {
            for place in places {
                if let Some(storage) = place.storage {
                    self.chunk_pages.release(storage);
                }
                if let Some((base, room)) = place.water {
                    self.water.give_back(base, room);
                }
            }
            return;
        }
        self.note_graphs(key, &sections);
        for (section, place) in sections.into_iter().zip(places) {
            let at = (key, section.section);
            if place.storage.is_none() && place.water.is_none() {
                self.remove_section(at);
                continue;
            }
            match place.water {
                Some((base, room)) => {
                    let mut source = section.prepared.water;
                    self.water
                        .install(Some(at), base, room, std::mem::take(&mut source));
                }
                None => self.water.remove(Some(at)),
            }
            let previous = self.chunks.get(&at).and_then(|gpu| gpu.storage);
            self.install_section(
                at,
                SectionFacts {
                    cutout_start: section.prepared.packed.cutout_start,
                    count: section.prepared.packed.indices.len() as u32,
                    bounds: section.prepared.bounds,
                    sky_baked: section.prepared.sky_baked,
                    portal: section.prepared.portal,
                    walked: true,
                },
                place.storage,
                #[cfg(debug_assertions)]
                &section.prepared.opaque,
            );
            if let Some(previous) = previous {
                self.chunk_pages.release(previous);
            }
        }
    }

    /// Finds places for the columns that wait, and sends them there.
    fn send_waiting(&mut self, started: Instant, budget: Duration) {
        let mut batch = Vec::new();
        let mut bytes = 0;
        while let Some((key, sections)) = self.arrivals.waiting.front() {
            if bytes >= BATCH_BYTES || !batch.is_empty() && started.elapsed() >= budget {
                break;
            }
            let key = *key;
            let size: usize = (sections.iter())
                .map(|section| section.prepared.bytes())
                .sum();
            let Some(places) = self.find_places(key) else {
                break;
            };
            let (_, sections) = self.arrivals.waiting.pop_front().expect("one is first");
            bytes += size;
            self.arrivals.number += 1;
            batch.push(Column {
                key,
                number: self.arrivals.number,
                sections,
                places,
            });
        }
        if batch.is_empty() {
            return;
        }
        let loader = self.arrivals.loader.as_ref();
        if loader.is_some_and(|loader| loader.order(Order::Load(batch))) {
            self.arrivals.out += 1;
        }
    }

    /// Places for the sections of the first column that waits. `None` if it must wait on, for a
    /// page or for more room for water.
    fn find_places(&mut self, key: ChunkPos) -> Option<Vec<Place>> {
        let stride = std::mem::size_of::<Vertex>() as u64;
        // The larger buffer is there: nothing more goes to the old one.
        if self.arrivals.water.is_some() {
            return None;
        }
        let limit = self.device.limits().max_buffer_size;
        self.water.limit = Some((limit / stride).min(u64::from(u32::MAX)) as u32);
        let (_, sections) = self.arrivals.waiting.pop_front()?;
        let mut places = Vec::with_capacity(sections.len());
        let mut found = true;
        let mut full = false;
        for section in &sections {
            let at = (key, section.section);
            let prepared = &section.prepared;
            let mut place = Place {
                storage: None,
                chunk: None,
                water: None,
                water_copies: None,
            };
            if prepared.packed.indices.len() > 0 && !prepared.packed.vertices.is_empty() {
                let previous = self.chunks.get(&at).and_then(|gpu| gpu.storage);
                let near = previous.map(|storage| storage.page()).into_iter();
                let near = near.chain(self.nearby_pages(at));
                let spare = &mut self.arrivals.page;
                place.storage =
                    (self.chunk_pages).place(&self.device, near, &prepared.packed, spare);
                let Some(storage) = place.storage else {
                    found = false;
                    break;
                };
                place.chunk = Some(
                    self.chunk_pages
                        .targets(&storage)
                        .map(|(buffer, at)| Copy { buffer, at }),
                );
            }
            let water = &prepared.water;
            if !water.mesh.indices.is_empty() {
                match self.water.reserve(water) {
                    Some((base, room)) => {
                        place.water = Some((base, room));
                        let end = u64::from(base + room) * stride;
                        let vertices = self.water_mesh.vertices.as_ref();
                        let Some(vertices) = vertices.filter(|buffer| buffer.size() >= end) else {
                            places.push(place);
                            found = false;
                            break;
                        };
                        let base = u64::from(base);
                        place.water_copies = Some((
                            Copy {
                                buffer: vertices.clone(),
                                at: base * stride,
                            },
                            self.water_indices.as_ref().map(|indices| Copy {
                                buffer: indices.clone(),
                                at: base * chunks::WATER_INDEX_BYTES,
                            }),
                        ));
                    }
                    None => full = true,
                }
            }
            places.push(place);
        }
        if full && !self.water_full_reported {
            self.report_water_full();
        }
        let needed = u64::from(self.water.end) * stride;
        self.arrivals.waiting.push_front((key, sections));
        self.ask_for_water(needed);
        let wants_page = self.arrivals.page.is_none() && !self.arrivals.page_asked;
        if wants_page && (!found || self.chunk_pages.nearly_full()) {
            let loader = self.arrivals.loader.as_ref();
            self.arrivals.page_asked = loader.is_some_and(|loader| loader.order(Order::Page));
        }
        if !found {
            for place in places {
                if let Some(storage) = place.storage {
                    self.chunk_pages.release(storage);
                }
                if let Some((base, room)) = place.water {
                    self.water.give_back(base, room);
                }
            }
            return None;
        }
        Some(places)
    }

    /// Has larger buffers made for the water once these are nearly full.
    fn ask_for_water(&mut self, needed: u64) {
        let held = self.water_mesh.vertices.as_ref().map_or(0, |b| b.size());
        let limit = self.device.limits().max_buffer_size;
        if needed * 8 <= held * FULL
            || held >= limit && needed <= held
            || self.arrivals.water_asked
            || self.arrivals.water.is_some()
        {
            return;
        }
        let vertices = chunks::water_size(needed.max(held), limit);
        let stride = std::mem::size_of::<Vertex>() as u64;
        let indices = (self.batched).then_some(vertices / stride * chunks::WATER_INDEX_BYTES);
        let loader = self.arrivals.loader.as_ref();
        self.arrivals.water_asked =
            loader.is_some_and(|loader| loader.order(Order::Water { vertices, indices }));
    }

    /// Puts the larger buffers in the old ones' stead, now that nothing is on its way there.
    fn change_water_buffers(&mut self) {
        let Some((vertices, indices)) = self.arrivals.water.take() else {
            return;
        };
        self.flush_arrivals();
        let olds = [
            self.water_mesh.vertices.replace(vertices),
            std::mem::replace(&mut self.water_indices, indices),
        ];
        let news = [&self.water_mesh.vertices, &self.water_indices];
        let mut encoder = self.device.create_command_encoder(&Default::default());
        for (old, new) in olds.iter().zip(news) {
            if let (Some(old), Some(new)) = (old, new) {
                encoder.copy_buffer_to_buffer(old, 0, new, 0, old.size().min(new.size()));
            }
        }
        self.queue.submit([encoder.finish()]);
    }
}

/// What the renderer keeps of a section beside its place on the card.
pub(super) struct SectionFacts {
    pub cutout_start: u32,
    pub count: u32,
    pub bounds: Option<Bounds>,
    pub sky_baked: bool,
    pub portal: bool,
    /// Drawn only when the section walk reaches it.
    pub walked: bool,
}
