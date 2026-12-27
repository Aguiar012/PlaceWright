-- The server's half of what a release build is trained on (`scripts/train.sh`): what
-- games' servers do most. Characters walk about, parts are made, moved and destroyed,
-- attributes change and remotes are fired.
local Players = game:GetService("Players")
local ReplicatedStorage = game:GetService("ReplicatedStorage")
local RunService = game:GetService("RunService")

local told = Instance.new("RemoteEvent")
told.Name = "TrainingTold"
told.Parent = ReplicatedStorage
local asked = Instance.new("RemoteFunction")
asked.Name = "TrainingAsked"
asked.Parent = ReplicatedStorage

local folder = Instance.new("Folder")
folder.Name = "Training"
folder.Parent = workspace

local random = Random.new(7)

local walkers = {}
for index = 1, 12 do
	local model = Players:CreateHumanoidModelFromDescription(Instance.new("HumanoidDescription"), Enum.HumanoidRigType.R15)
	model.Name = `Walker{index}`
	model:PivotTo(CFrame.new(random:NextNumber(-40, 40), 6, random:NextNumber(-40, 40)))
	model.Parent = folder
	table.insert(walkers, model)
end

local bag = {}
asked.OnServerInvoke = function(player, item: string, count: number)
	local held = bag[player] or {}
	bag[player] = held
	held[item] = (held[item] or 0) + count
	return held
end

local parts = {}
local tick = 0
RunService.Heartbeat:Connect(function(passed)
	tick += 1
	if tick % 90 == 1 then
		for _, model in walkers do
			local humanoid = model:FindFirstChildOfClass("Humanoid")
			if humanoid then
				humanoid:MoveTo(Vector3.new(random:NextNumber(-60, 60), 3, random:NextNumber(-60, 60)))
			end
		end
	end
	if tick % 6 == 0 then
		local part = Instance.new("Part")
		part.Size = Vector3.new(random:NextNumber(1, 3), random:NextNumber(1, 3), random:NextNumber(1, 3))
		part.CFrame = CFrame.new(random:NextNumber(-30, 30), 25, random:NextNumber(-30, 30))
			* CFrame.Angles(random:NextNumber(0, 3), random:NextNumber(0, 3), 0)
		part.Color = Color3.fromHSV(random:NextNumber(), 0.6, 0.9)
		part:SetAttribute("Made", tick)
		part.Parent = folder
		table.insert(parts, part)
		if #parts > 60 then
			table.remove(parts, 1):Destroy()
		end
	end
	for index, part in parts do
		if (index + tick) % 10 == 0 then
			part:SetAttribute("Seen", tick)
		end
	end
	if tick % 12 == 0 then
		told:FireAllClients({ tick = tick, passed = passed, names = { "wood", "stone", "berry" }, at = Vector3.new(tick, 0, 1) })
	end
end)
