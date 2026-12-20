// CS_TranslateTables: the GPU prelude that translates dirty guest descriptor
// tables into host descriptor-heap slots (FUNK 2 Tier 4.3, "GPU-driven
// descriptor table & constant staging"). A layer-internal compute pass, not a
// title-program replacement: no title program names it, and the prelude
// dispatch that would run it is not wired yet (`tablefill::gpu_tables_enabled`
// stays off).
//
// One thread translates one dirty record, three dwords read from `dirty`:
//   +0  table_entry_offset  the byte offset in `output` the translated slot
//                           is stored to
//   +4  guest_va_lo         the guest virtual address of the descriptor, low
//   +8  guest_va_hi         and high 32 bits
//
// The page table maps a guest page to the host descriptor-heap slot that holds
// its descriptor: word p of `page_table` (a flat ByteAddressBuffer) is the slot
// for guest page p, or TABLE_SLOT_INVALID (0) when nothing maps the page. A
// guest address whose page lies at or past TABLE_PAGE_TABLE_ENTRIES is unmapped
// too. An unmapped record is written as NULL_SLOT (the heap's null descriptor),
// never slot 0, so no guest descriptor is translated to a title slot it does
// not name. The page math here must match `tablefill::guest_va_page` exactly.
//
// Bindings (the layer's own root signature, space1):
//   b0 space0  UserData: ud[0].x = entry_count
//   t0 space1  page_table (ByteAddressBuffer)
//   t1 space1  dirty      (ByteAddressBuffer, 12 bytes a record)
//   u0 space1  output     (RWByteAddressBuffer)

#include "view_heap_layout.hlsli"

#define TABLE_PAGE_SHIFT        12u
#define TABLE_PAGE_TABLE_ENTRIES (1u << 20u)
#define TABLE_SLOT_INVALID      0u
#define TABLE_ENTRY_BYTES       12u

cbuffer UserData : register(b0, space0)
{
    uint4 ud[1];
};

ByteAddressBuffer  page_table : register(t0, space1);
ByteAddressBuffer  dirty      : register(t1, space1);
RWByteAddressBuffer output     : register(u0, space1);

[numthreads(64, 1, 1)]
void main(uint3 gid : SV_GroupID, uint gtid : SV_GroupThreadID)
{
    uint i = gid.x * 64u + gtid.x;
    if (i >= ud[0].x)
        return;

    uint off = i * TABLE_ENTRY_BYTES;
    uint table_entry_offset = dirty.Load(off);
    uint guest_va_lo        = dirty.Load(off + 4u);
    uint guest_va_hi        = dirty.Load(off + 8u);

    uint64_t guest_va = (uint64_t(guest_va_hi) << 32u) | uint64_t(guest_va_lo);
    uint64_t page     = guest_va >> TABLE_PAGE_SHIFT;

    uint slot = TABLE_SLOT_INVALID;
    if (page < uint64_t(TABLE_PAGE_TABLE_ENTRIES))
    {
        slot = page_table.Load(uint(page) << 2u);
    }

    output.Store(table_entry_offset, (slot == TABLE_SLOT_INVALID) ? NULL_SLOT : slot);
}
