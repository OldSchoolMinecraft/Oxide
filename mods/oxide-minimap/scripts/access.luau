--!strict
-- What the map may show. In a world of the player's own that is everything. On a server the
-- cave view and the radar are the server's to allow, in Rei's Minimap's way: a chat line
-- within ten seconds of joining with §0§0, a code for each thing allowed, and §e§f.

local settings = require("settings")

local access = {}

local SECTION = "\u{00A7}"
local OPEN, CLOSE = SECTION .. "0" .. SECTION .. "0", SECTION .. "e" .. SECTION .. "f"
local WELCOME_SECONDS = 10

local CODES = { ["1"] = "cave", ["2"] = "player", ["3"] = "animal", ["4"] = "mob", ["5"] = "slime", ["6"] = "squid" }
local KINDS = { "player", "animal", "mob", "slime", "squid" }

-- What the server is remembered by.
local function place(): string?
	return (if oxide.has("client.friend") then oxide.client.friend() else nil) or oxide.client.server()
end

-- What the server said it allows; nil while it has said nothing.
local grant: { [string]: boolean }? = nil
local own = true
local welcomeUntil = 0

-- The codes between the two marks, or nil if the line is only an ordinary one. The first run
-- that is nothing but codes counts.
function access.read(line: string): { [string]: boolean }?
	local from = 1
	while true do
		local _, last = string.find(line, OPEN, from, true)
		if not last then
			return nil
		end
		from = last + 1
		local finish = string.find(line, CLOSE, from, true)
		local codes = finish and string.sub(line, from, finish - 1) or ""
		local allowed: { [string]: boolean } = {}
		local at = 1
		while at <= #codes do
			local code = string.match(codes, "^" .. SECTION .. "([1-9a-d])", at)
			if not code then
				break
			end
			if CODES[code] then
				allowed[CODES[code]] = true
			end
			at += #SECTION + 1
		end
		if codes ~= "" and at > #codes then
			return allowed
		end
	end
end

-- `midway` when the mod starts in a world already joined: the server's line is long gone, and
-- what it said is what was kept of it.
function access.join(midway: boolean?)
	own = oxide.client.singleplayer()
	grant = nil
	welcomeUntil = oxide.timer.now() + WELCOME_SECONDS
	if midway then
		welcomeUntil = 0
		local kept = oxide.storage.get("grant")
		if type(kept) == "table" and kept.server == place() then
			grant = kept.allowed
		end
	elseif not own then
		oxide.storage.delete("grant")
	end
end

function access.chat(line: string)
	if own or grant or oxide.timer.now() >= welcomeUntil then
		return
	end
	grant = access.read(line)
	if grant then
		oxide.storage.set("grant", { server = place(), allowed = grant })
	end
end

function access.allows(what: string): boolean
	if what == "radar" then
		for _, kind in KINDS do
			if access.allows(kind) then
				return true
			end
		end
		return false
	end
	if own then
		return true
	elseif grant then
		return grant[what] == true
	end
	-- A server that says nothing of it: the radar is the player's choice, the caves are not.
	return what ~= "cave" and settings.now.unannounced and oxide.timer.now() >= welcomeUntil
end

return access
