-- The client's half of what a release build is trained on (`scripts/train.sh`): what
-- games' clients do most. An interface that is made, laid out and changed, tweens, rays,
-- arithmetic on vectors and frames, tables, strings and closures.
local CollectionService = game:GetService("CollectionService")
local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")
local TweenService = game:GetService("TweenService")

local player = Players.LocalPlayer
local told = ReplicatedStorage:WaitForChild("TrainingTold")
local asked = ReplicatedStorage:WaitForChild("TrainingAsked")

local screen = Instance.new("ScreenGui")
screen.Name = "Training"
screen.ResetOnSpawn = false
screen.Parent = player:WaitForChild("PlayerGui")

local list = Instance.new("ScrollingFrame")
list.Size = UDim2.fromScale(0.25, 0.6)
list.Position = UDim2.fromScale(0.73, 0.2)
list.BackgroundTransparency = 0.4
list.AutomaticCanvasSize = Enum.AutomaticSize.Y
list.Parent = screen
local layout = Instance.new("UIListLayout")
layout.Padding = UDim.new(0, 4)
layout.SortOrder = Enum.SortOrder.LayoutOrder
layout.Parent = list

-- Components in the way games' interface libraries make them: tables of what is wanted,
-- compared with what there is.
local Row = {}
Row.__index = Row
function Row.new(index: number)
	local frame = Instance.new("Frame")
	frame.Size = UDim2.new(1, -8, 0, 28)
	frame.LayoutOrder = index
	local corner = Instance.new("UICorner")
	corner.CornerRadius = UDim.new(0, 6)
	corner.Parent = frame
	local label = Instance.new("TextLabel")
	label.Size = UDim2.fromScale(1, 1)
	label.BackgroundTransparency = 1
	label.TextScaled = index % 3 == 0
	label.Parent = frame
	frame.Parent = list
	return setmetatable({ frame = frame, label = label, last = {} }, Row)
end
function Row:render(wanted)
	for key, value in wanted do
		if self.last[key] ~= value then
			self.last[key] = value
			if key == "text" then
				self.label.Text = value
			elseif key == "color" then
				self.frame.BackgroundColor3 = value
			end
		end
	end
end

local rows = {}
for index = 1, 24 do
	rows[index] = Row.new(index)
end

local state = { counts = {}, order = {} }
local listeners = {}
local function subscribe(listener)
	table.insert(listeners, listener)
	return function()
		table.remove(listeners, table.find(listeners, listener))
	end
end
local function dispatch(change)
	local nextState = table.clone(state)
	nextState.counts = table.clone(state.counts)
	change(nextState)
	state = nextState
	for _, listener in listeners do
		listener(state)
	end
end
subscribe(function(now)
	table.clear(now.order)
	for name in now.counts do
		table.insert(now.order, name)
	end
	table.sort(now.order, function(a, b)
		return now.counts[a] > now.counts[b] or (now.counts[a] == now.counts[b] and a < b)
	end)
	for index, row in rows do
		local name = now.order[(index - 1) % math.max(#now.order, 1) + 1]
		row:render({
			text = if name then string.format("%s: %d", name:upper(), now.counts[name]) else "",
			color = Color3.fromHSV(index / 24, 0.5, 0.8),
		})
	end
end)

told.OnClientEvent:Connect(function(news)
	dispatch(function(draft)
		for index, name in news.names do
			draft.counts[name] = (draft.counts[name] or 0) + (news.tick // index) % 5
		end
	end)
end)
task.spawn(function()
	while true do
		local held = asked:InvokeServer("berry", 1)
		screen:SetAttribute("Held", held.berry)
		task.wait(0.5)
	end
end)
task.spawn(function()
	local direction = 1
	while true do
		direction = -direction
		TweenService:Create(
			list,
			TweenInfo.new(0.8, Enum.EasingStyle.Quad, Enum.EasingDirection.InOut),
			{ Position = UDim2.fromScale(0.73 + 0.01 * direction, 0.2) }
		):Play()
		task.wait(1)
	end
end)

local spinners = {}
for index = 1, 80 do
	local part = Instance.new("Part")
	part.Anchored = true
	part.CanCollide = false
	part.Size = Vector3.one
	part:AddTag("TrainingSpinner")
	part.Parent = workspace
	spinners[part] = index
end

local clock = 0
RunService.RenderStepped:Connect(function(passed)
	clock += passed
	local camera = workspace.CurrentCamera
	local eye = camera.CFrame
	for _, part in CollectionService:GetTagged("TrainingSpinner") do
		local angle = clock + spinners[part] / 80 * 2 * math.pi
		local at = Vector3.new(math.cos(angle) * 30, 6 + math.sin(angle * 3), math.sin(angle) * 30)
		local ahead = (at - eye.Position).Unit
		if ahead:Dot(eye.LookVector) > -0.5 then
			part.CFrame = CFrame.lookAt(at, eye.Position):Lerp(CFrame.new(at) * CFrame.Angles(0, angle, 0), 0.3)
		end
	end
end)

local rays = RaycastParams.new()
rays.FilterType = Enum.RaycastFilterType.Exclude
RunService.Heartbeat:Connect(function()
	local character = player.Character
	local root = character and character:FindFirstChild("HumanoidRootPart")
	if not root then
		return
	end
	rays.FilterDescendantsInstances = { character }
	local nearest, best = nil, math.huge
	for index = 1, 12 do
		local angle = index / 12 * 2 * math.pi
		local hit = workspace:Raycast(root.Position, Vector3.new(math.cos(angle) * 40, -4, math.sin(angle) * 40), rays)
		if hit and hit.Distance < best then
			nearest, best = hit.Instance, hit.Distance
		end
	end
	local words = {}
	for word in string.gmatch(nearest and nearest:GetFullName() or "nothing at all", "%w+") do
		table.insert(words, word:lower())
	end
	screen:SetAttribute("Nearest", table.concat(words, " "))
end)
