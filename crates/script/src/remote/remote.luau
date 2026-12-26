-- The parts of remotes and bindables that wait for a script's function: they are
-- written here because a function that yields can be waited for only from Luau.

local raw = ...
local yield, pcall = coroutine.yield, pcall
local copy, callback_of, across = raw.copy, raw.callback_of, raw.across

-- The callback runs in the thread that invokes it, so that its error, its traceback
-- and its waiting are the invoker's own. With no callback yet, the thread waits and is
-- resumed with one. A callback of another actor runs in a thread of that actor instead,
-- and the invoker waits for what it gives.
local function call(callback, is_across, ...)
	if not is_across then
		return copy(callback(...))
	end
	local started, problem = across(callback, ...)
	if not started then
		return false, problem
	end
	return yield()
end

local function invoke(self, ok, ...)
	if not ok then
		return false, (...)
	end
	local found, callback, is_across = callback_of(self)
	if not found then
		return false, callback
	end
	if not callback then
		callback, is_across = yield()
	end
	return call(callback, is_across, ...)
end

raw.methods.Invoke = function(self, ...)
	return invoke(self, copy(...))
end

-- Runs a callback for the other side in a thread of its own.
return function(callback, done, ...)
	done(pcall(callback, ...))
end
