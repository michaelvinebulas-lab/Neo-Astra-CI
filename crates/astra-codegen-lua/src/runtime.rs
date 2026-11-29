//! Embedded Lua runtime prelude.
//!
//! Every generated translation unit starts with this dependency-free Lua
//! chunk. It models Neo Astra's portable managed values (tagged Option/Result
//! tables, insertion-ordered maps, tuple/struct/enum tables) and the handful of
//! host helpers the emitter uses. Nothing here requires `luarocks` or a
//! non-standard library; `utf8` is used only when the host Lua provides it.

/// Runtime prelude injected at the top of generated Lua source.
pub const PRELUDE: &str = r#"
-- astra-codegen-lua runtime prelude (embedded, dependency free).
local Astra = {}

-- ── Option / Result tables ────────────────────────────────────────────────────

function Astra.none()
    return { __astra_tag = "None" }
end

function Astra.some(value)
    return { __astra_tag = "Some", __astra_value = value }
end

function Astra.ok(value)
    return { __astra_tag = "Ok", __astra_value = value }
end

function Astra.err(value)
    return { __astra_tag = "Err", __astra_value = value }
end

function Astra.tag(value)
    if type(value) == "table" and type(value.__astra_tag) == "string" then
        return value.__astra_tag
    end
    return nil
end

function Astra.is_none(value) return Astra.tag(value) == "None" end
function Astra.is_some(value) return Astra.tag(value) == "Some" end
function Astra.is_ok(value) return Astra.tag(value) == "Ok" end
function Astra.is_err(value) return Astra.tag(value) == "Err" end

function Astra.unwrap(value)
    if Astra.is_some(value) or Astra.is_ok(value) then
        return value.__astra_value
    end
    if Astra.is_err(value) then
        error("Astra.unwrap: called on " .. Astra.display(value.__astra_value), 0)
    end
    error("Astra.unwrap: called on None", 0)
end

function Astra.unwrap_or(value, fallback)
    if Astra.is_some(value) or Astra.is_ok(value) then
        return value.__astra_value
    end
    if Astra.is_err(value) then
        return value.__astra_value
    end
    return fallback
end

-- `?` propagation: Ok/Some values unwrap; Err values raise a Lua error.
function Astra.try(value)
    if Astra.is_err(value) then
        error("propagated " .. Astra.display(value.__astra_value), 0)
    end
    if Astra.is_some(value) or Astra.is_ok(value) then
        return value.__astra_value
    end
    return value
end

-- ── Ordered maps ─────────────────────────────────────────────────────────────

local astra_key_ids = setmetatable({}, { __mode = "k" })
local astra_next_key_id = 0

function Astra.key(value)
    local kind = type(value)
    if kind == "nil" then return "nil:" end
    if kind == "string" then return "s:" .. value end
    if kind == "number" then return "n:" .. tostring(value) end
    if kind == "boolean" then return "b:" .. tostring(value) end
    if kind == "table" then
        local id = astra_key_ids[value]
        if id == nil then
            astra_next_key_id = astra_next_key_id + 1
            id = astra_next_key_id
            astra_key_ids[value] = id
        end
        return "t:" .. tostring(id)
    end
    return kind .. ":" .. tostring(value)
end

function Astra.map()
    return { __astra_map = true, __astra_keys = {}, __astra_values = {} }
end

function Astra.map_of(entries)
    local result = Astra.map()
    for i = 1, #entries do
        Astra.map_insert(result, entries[i][1], entries[i][2])
    end
    return result
end

function Astra.map_insert(map, key, value)
    local encoded = Astra.key(key)
    if map.__astra_values[encoded] == nil then
        map.__astra_keys[#map.__astra_keys + 1] = { key = key, value = value }
    else
        for i = 1, #map.__astra_keys do
            if Astra.key(map.__astra_keys[i].key) == encoded then
                map.__astra_keys[i].value = value
                break
            end
        end
    end
    map.__astra_values[encoded] = value
    return map
end

function Astra.map_get(map, key)
    local value = map.__astra_values[Astra.key(key)]
    if value == nil then return Astra.none() end
    return Astra.some(value)
end

function Astra.map_has(map, key)
    return map.__astra_values[Astra.key(key)] ~= nil
end

function Astra.map_len(map)
    return #map.__astra_keys
end

function Astra.map_keys(map)
    local result = {}
    for i = 1, #map.__astra_keys do
        result[i] = map.__astra_keys[i].key
    end
    return result
end

function Astra.map_remove(map, key)
    local encoded = Astra.key(key)
    local removed = map.__astra_values[encoded]
    if removed == nil then return Astra.none() end
    for i = 1, #map.__astra_keys do
        if Astra.key(map.__astra_keys[i].key) == encoded then
            table.remove(map.__astra_keys, i)
            break
        end
    end
    map.__astra_values[encoded] = nil
    return Astra.some(removed)
end

-- ── Tuple / struct / enum tables ─────────────────────────────────────────────

function Astra.tuple(...)
    local result = { ... }
    result.__astra_tuple = true
    return result
end

function Astra.struct(name, fields)
    return { __astra_struct = name, __astra_fields = fields }
end

function Astra.enum(name, variants)
    local result = { __astra_enum = name }
    for key, value in pairs(variants) do result[key] = value end
    return result
end

function Astra.variant(enum_name, variant_name, fields)
    local result = fields or {}
    result.__astra_enum = enum_name
    result.__astra_variant = variant_name
    return result
end

function Astra.struct_init(shape, fields)
    local result = {}
    for i = 1, #shape.__astra_fields do
        local field = shape.__astra_fields[i]
        result[field] = fields[field]
    end
    result.__astra_struct = shape.__astra_struct
    return result
end

-- ── String / byte helpers ────────────────────────────────────────────────────

function Astra.char_count(text)
    if utf8 and utf8.len then
        local count = utf8.len(text)
        if count ~= nil then return count end
    end
    return #text
end

-- Neo Astra slices use half-open, zero-based byte offsets.
function Astra.slice(text, start, finish)
    local from = math.floor(start) + 1
    if finish == nil then return text:sub(from) end
    local to = math.floor(finish)
    if to < from - 1 then return "" end
    return text:sub(from, to)
end

function Astra.byte_at(text, index)
    if index < 0 or index >= #text then return Astra.none() end
    return Astra.some(string.byte(text, math.floor(index) + 1))
end

function Astra.char_at(text, index)
    if index < 0 or index >= Astra.char_count(text) then return Astra.none() end
    local offset = 0
    local position = 1
    for _, codepoint in utf8.codes(text) do
        if offset == index then return Astra.some(utf8.char(codepoint)) end
        offset = offset + 1
        position = position + 1
    end
    return Astra.none()
end

function Astra.bytes(text)
    local result = {}
    for i = 1, #text do result[#result + 1] = string.byte(text, i) end
    return result
end

function Astra.bytes_new(length)
    local result = {}
    for _ = 1, math.max(0, math.floor(length)) do result[#result + 1] = 0 end
    return result
end

function Astra.parse_int(text)
    local value = tonumber(text)
    if value == nil or value ~= math.floor(value) then
        return Astra.err("ParseIntError")
    end
    return Astra.ok(math.floor(value))
end

-- ── Arrays, indexing, printing ───────────────────────────────────────────────

function Astra.push(array, value)
    array[#array + 1] = value
    return array
end

function Astra.index(value, key)
    if type(key) == "number" then
        return value[math.floor(key) + 1]
    end
    if type(value) == "table" and value.__astra_map then
        local found = Astra.map_get(value, key)
        if Astra.is_some(found) then return Astra.unwrap(found) end
        return nil
    end
    return value[key]
end

function Astra.set_index(value, key, item)
    if type(key) == "number" then
        value[math.floor(key) + 1] = item
    elseif type(value) == "table" and value.__astra_map then
        Astra.map_insert(value, key, item)
    else
        value[key] = item
    end
    return item
end

function Astra.len(value)
    if type(value) == "table" and value.__astra_map then
        return Astra.map_len(value)
    end
    return #value
end

function Astra.display(value)
    local kind = type(value)
    if kind == "nil" then return "nil" end
    if kind == "string" then return value end
    if kind == "boolean" then return tostring(value) end
    if kind == "number" then
        if value == math.floor(value) then return string.format("%d", value) end
        return tostring(value)
    end
    if kind == "table" then
        local tag = Astra.tag(value)
        if tag == "Some" or tag == "Ok" or tag == "Err" then
            return tag .. "(" .. Astra.display(value.__astra_value) .. ")"
        end
        if tag == "None" then return "None" end
        if value.__astra_variant ~= nil then
            local fields = {}
            for i = 1, #value do fields[#fields + 1] = Astra.display(value[i]) end
            if #fields == 0 then return value.__astra_variant end
            return value.__astra_variant .. "(" .. table.concat(fields, ", ") .. ")"
        end
        if value.__astra_map then
            local parts = {}
            for i = 1, #value.__astra_keys do
                local entry = value.__astra_keys[i]
                parts[#parts + 1] = Astra.display(entry.key) .. ": " .. Astra.display(entry.value)
            end
            return "{" .. table.concat(parts, ", ") .. "}"
        end
        local parts = {}
        for i = 1, #value do parts[#parts + 1] = Astra.display(value[i]) end
        return "[" .. table.concat(parts, ", ") .. "]"
    end
    return tostring(value)
end

function Astra.print(value)
    io.write(Astra.display(value))
end

function Astra.println(value)
    io.write(Astra.display(value), "\n")
end

function Astra.assert(condition, message)
    if not condition then error(message or "assertion failed", 0) end
end

function Astra.wrap_add(a, b) return a + b end
function Astra.wrap_sub(a, b) return a - b end
function Astra.wrap_mul(a, b) return a * b end

"#;
