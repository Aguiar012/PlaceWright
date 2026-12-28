-- The default animation script: plays idle, walk, jump, fall, climb, sit, or one of the
-- two swims on the character it is in, from what its Humanoid is doing, and holds its arm
-- out for a tool. A head that has a face wears the mood its description names. Original work, written against the
-- engine's own script API.

local character = script.Parent
local humanoid = character:WaitForChild("Humanoid")
local animator = humanoid:WaitForChild("Animator")

-- A character of six parts has the same clips made for its own joints.
local classic = humanoid.RigType == Enum.HumanoidRigType.R6
local CLIPS = "placewright://animations/" .. if classic then "classic/" else ""

-- The speed, in studs a second, at which the walk clip's feet do not slide.
local WALK_AUTHORED_SPEED = 16
-- Below this speed the character stands.
local MOVING_ABOVE = 0.5
-- From this speed it runs, where a game gave the run an animation of its own.
local RUNNING_FROM = 12
-- The speed, in studs a second, at which the swim plays as it was made: one stroke
-- every second.
local SWIM_AUTHORED_SPEED = 11.5
-- Below this speed a swimmer treads water. One that floats up from the deep is faster,
-- and strokes slowly.
local SWIMMING_ABOVE = 2
-- The speed, in studs a second, at which the climb plays as it was made.
local CLIMB_AUTHORED_SPEED = 8
-- Seconds each change takes to fade.
local CLIMB_FADE = 0.15
local SIT_FADE = 0.2
local TOOL_FADE = 0.1
local SWIM_FADE = 0.3
local WALK_FADE = 0.15
local JUMP_FADE = 0.1
local FALL_FADE = 0.3
local LAND_FADE = 0.1
local DEATH_FADE = 0.2

-- Seconds an animation takes to give way to the one a game puts in its place.
local CHANGE_FADE = 0.1

-- The property of a HumanoidDescription that gives another animation for each.
local DESCRIBED = {
	idle = "IdleAnimation",
	walk = "WalkAnimation",
	run = "RunAnimation",
	jump = "JumpAnimation",
	fall = "FallAnimation",
	swim = "SwimAnimation",
	climb = "ClimbAnimation",
}

-- The priority is set here, not left to the clip, so that a developer's own clip
-- put in place of one of these layers as the original does. Idle is the lowest and plays
-- all the time; the others play over it. What the arm with a tool does goes over what the
-- body does.
local PRIORITY = {
	idle = Enum.AnimationPriority.Idle,
	walk = Enum.AnimationPriority.Movement,
	run = Enum.AnimationPriority.Movement,
	jump = Enum.AnimationPriority.Action,
	fall = Enum.AnimationPriority.Action,
	swim = Enum.AnimationPriority.Movement,
	swimidle = Enum.AnimationPriority.Movement,
	climb = Enum.AnimationPriority.Movement,
	sit = Enum.AnimationPriority.Movement,
	toolnone = Enum.AnimationPriority.Action,
	toolslash = Enum.AnimationPriority.Action2,
	toollunge = Enum.AnimationPriority.Action2,
}

-- What a tool asks for by a StringValue named toolanim.
local TOOL_MOVES = { Slash = "toolslash", Lunge = "toollunge" }

-- What plays in each state is an Animation in the value of its name in this script, where a
-- game finds it and may put another. These are all of them that play something.
local function animationsOf(name)
	local found = {}
	local holder = script:FindFirstChild(name)
	for _, child in if holder then holder:GetChildren() else {} do
		if child:IsA("Animation") and child.AnimationId ~= "" then
			table.insert(found, child)
		end
	end
	return found
end

-- One of them by chance, the likelier the greater the number in its Weight.
local function choose(name)
	local found = animationsOf(name)
	local weights, total = {}, 0
	for at, animation in found do
		local weight = animation:FindFirstChild("Weight")
		weights[at] = if weight and weight:IsA("NumberValue") then math.max(weight.Value, 0) else 1
		total += weights[at]
	end
	local left = math.random() * total
	for at, animation in found do
		left -= weights[at]
		if left <= 0 then
			return animation
		end
	end
	return found[#found]
end

-- The track of each animation of a state, by its id, and the one that plays now or did last.
local tracks = {}
local playing = {}
local dead = false

local start

local function trackOf(name, animation)
	local id = animation.AnimationId
	local known = tracks[name]
	if not known then
		known = {}
		tracks[name] = known
	end
	if not known[id] then
		local track = animator:LoadAnimation(animation)
		track.Priority = PRIORITY[name]
		known[id] = track
		if name == "idle" then
			-- Each time round it may be another's turn.
			track.DidLoop:Connect(function()
				if playing.idle == track and #animationsOf(name) > 1 then
					start(name, CHANGE_FADE)
				end
			end)
		end
	end
	return known[id]
end

local function stop(name, fade)
	if playing[name] then
		playing[name]:Stop(fade)
		playing[name] = nil
	end
end

function start(name, fade)
	local animation = choose(name)
	local track = animation and trackOf(name, animation)
	if track and track == playing[name] and track.IsPlaying and track.Looped then
		return
	end
	stop(name, fade)
	if track then
		playing[name] = track
		track:Play(fade)
	end
end

local function atSpeed(name, rate)
	if playing[name] then
		playing[name]:AdjustSpeed(rate)
	end
end

local speed = 0
-- Whether it walks or runs, and which.
local moving = nil
local airborne = false
-- Which of the two swims plays, while the character swims.
local swimming = nil
-- Whether it climbs or sits.
local posture = nil

-- A run that is the walk goes on from it, without a break.
local function gait()
	if speed >= RUNNING_FROM then
		local walk, run = animationsOf("walk")[1], animationsOf("run")[1]
		if run and not (walk and walk.AnimationId == run.AnimationId) then
			return "run"
		end
	end
	return "walk"
end

local function stopWalk()
	if moving then
		stop(moving, WALK_FADE)
		moving = nil
	end
end

local function onGround()
	if dead or airborne or swimming or posture then
		return
	end
	if speed > MOVING_ABOVE then
		local now = gait()
		if moving ~= now then
			stopWalk()
			moving = now
			start(now, WALK_FADE)
		end
		atSpeed(now, speed / WALK_AUTHORED_SPEED)
	else
		stopWalk()
	end
end

local function leaveGround()
	airborne = true
	stopWalk()
end

local function land()
	if airborne then
		airborne = false
		stop("jump", LAND_FADE)
		stop("fall", LAND_FADE)
	end
end

local function inWater(swimSpeed)
	if dead then
		return
	end
	local now = if swimSpeed > SWIMMING_ABOVE then "swim" else "swimidle"
	if swimming ~= now then
		if swimming then
			stop(swimming, SWIM_FADE)
		end
		swimming = now
		start(now, SWIM_FADE)
	end
	if now == "swim" then
		atSpeed(now, swimSpeed / SWIM_AUTHORED_SPEED)
	end
end

local function leaveWater()
	if swimming then
		stop(swimming, SWIM_FADE)
		swimming = nil
	end
end

local function setPosture(name, fade)
	if posture == name then
		return
	end
	if posture then
		stop(posture, fade)
	end
	posture = name
	if name then
		stopWalk()
		start(name, fade)
	end
end

local function onState(_, new)
	if dead then
		return
	end
	if new == Enum.HumanoidStateType.Climbing or new == Enum.HumanoidStateType.Seated then
		leaveWater()
		land()
		local climbs = new == Enum.HumanoidStateType.Climbing
		setPosture(if climbs then "climb" else "sit", if climbs then CLIMB_FADE else SIT_FADE)
		return
	end
	setPosture(nil, CLIMB_FADE)
	if new == Enum.HumanoidStateType.Swimming then
		stopWalk()
		-- A jump out of the water is still in it for a moment, and goes on; it ends by
		-- itself.
		airborne = false
		stop("fall", LAND_FADE)
		inWater(0)
		return
	end
	leaveWater()
	if new == Enum.HumanoidStateType.Jumping then
		leaveGround()
		start("jump", JUMP_FADE)
	elseif new == Enum.HumanoidStateType.Freefall then
		leaveGround()
		-- A jump plays to its end and stops itself; the fall fades in under it.
		start("fall", FALL_FADE)
	else
		land()
		onGround()
	end
end

humanoid.Running:Connect(function(newSpeed)
	speed = newSpeed
	onGround()
end)
humanoid.Swimming:Connect(function(newSpeed)
	if humanoid:GetState() == Enum.HumanoidStateType.Swimming then
		inWater(newSpeed)
	end
end)
humanoid.Climbing:Connect(function(newSpeed)
	atSpeed("climb", newSpeed / CLIMB_AUTHORED_SPEED)
end)
humanoid.StateChanged:Connect(onState)

-- The tool in the hand, and what it asks the arm to do.
local held = nil

local function onToolMove(value)
	local move = value:IsA("StringValue") and value.Name == "toolanim" and TOOL_MOVES[value.Value]
	if move then
		start(move, 0.05)
	end
end

local function onHeld()
	local tool = character:FindFirstChildOfClass("Tool")
	if tool and not tool:FindFirstChild("Handle") then
		tool = nil
	end
	if tool == held or dead then
		return
	end
	if tool then
		if not held then
			start("toolnone", TOOL_FADE)
		end
		local moves
		moves = tool.ChildAdded:Connect(function(child)
			if held == tool then
				onToolMove(child)
			else
				moves:Disconnect()
			end
		end)
	else
		stop("toolnone", TOOL_FADE)
	end
	held = tool
end

character.ChildAdded:Connect(onHeld)
character.ChildRemoved:Connect(onHeld)
humanoid.Died:Connect(function()
	dead = true
	for name in PRIORITY do
		stop(name, DEATH_FADE)
	end
end)

-- What a state plays is another now: what goes on goes on with that.
local function changed(name)
	if dead then
		return
	end
	local was = playing[name]
	if was and was.IsPlaying and was.Looped then
		local rate = was.Speed
		start(name, CHANGE_FADE)
		atSpeed(name, rate)
	end
	-- Which of the two it is goes by whether they are the same.
	if name == "walk" or name == "run" then
		onGround()
	end
end

local function watch(thing)
	local holder = thing.Parent
	if not (thing:IsA("Animation") and holder and holder.Parent == script and PRIORITY[holder.Name]) then
		return
	end
	local name = holder.Name
	if thing.AnimationId ~= "" then
		trackOf(name, thing)
	end
	thing:GetPropertyChangedSignal("AnimationId"):Connect(function()
		if thing.Parent == holder then
			changed(name)
		end
	end)
end

-- The states whose animation the description names, which are its own again without it.
local described = {}

-- A character that is dressed may move in a way of its own. What it wears is made for a body
-- of fifteen parts.
local function describe()
	local description = humanoid:FindFirstChildOfClass("HumanoidDescription")
	for name, property in if classic then {} else DESCRIBED do
		local asset = if description then description[property] else 0
		local id = nil
		if asset ~= 0 then
			id = "rbxassetid://" .. string.format("%d", asset)
		elseif described[name] then
			id = CLIPS .. if name == "run" then "walk" else name
		end
		described[name] = asset ~= 0
		for _, animation in if id then animationsOf(name) else {} do
			animation.AnimationId = id
		end
	end
end

for name in if classic then PRIORITY else {} do
	for _, animation in animationsOf(name) do
		-- One that a game put there stays.
		local clip = string.match(animation.AnimationId, "^placewright://animations/(%w+)$")
		if clip then
			animation.AnimationId = CLIPS .. clip
		end
	end
end
describe()
for _, thing in script:GetDescendants() do
	watch(thing)
end
script.DescendantAdded:Connect(function(thing)
	watch(thing)
	local holder = thing:IsA("Animation") and thing.Parent
	if holder and holder.Parent == script then
		changed(holder.Name)
	end
end)
humanoid.ApplyDescriptionFinished:Connect(describe)

-- What the face shows while nothing else moves it: under every other animation, over and
-- over. A face that is to stand still stays as the mood begins, and the engine lets
-- nothing else move it.
local mood, moodId, moodStill = nil, 0, false

local function onMood()
	local head = character:FindFirstChild("Head")
	local face = head and head:FindFirstChildOfClass("FaceControls")
	local description = humanoid:FindFirstChildOfClass("HumanoidDescription")
	local id = if face and description then description.MoodAnimation else 0
	local still = id ~= 0 and description.StaticFacialAnimation
	if id == moodId and still == moodStill then
		return
	end
	moodId, moodStill = id, still
	if mood then
		mood:Stop(0)
		mood = nil
	end
	if id ~= 0 then
		local animation = Instance.new("Animation")
		animation.Name = "mood"
		animation.AnimationId = "rbxassetid://" .. string.format("%d", id)
		mood = animator:LoadAnimation(animation)
		mood.Priority = Enum.AnimationPriority.Core
		mood.Looped = true
		mood:Play(0, 1, if still then 0 else 1)
	end
end

humanoid.ApplyDescriptionFinished:Connect(onMood)
character.DescendantAdded:Connect(function(thing)
	if thing:IsA("FaceControls") then
		onMood()
	end
end)

start("idle", 0)
onState(nil, humanoid:GetState())
onHeld()
onMood()
