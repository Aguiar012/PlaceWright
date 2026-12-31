-- A picture that stands still, of all a renderer is given: parts, a mesh with an image of its
-- own, decals, terrain, the character, and an interface of words, an image, a picture in the
-- picture and an image drawn here once and never again. Run on the client of the place of assets.
local player = game:GetService("Players").LocalPlayer
local character = player.Character or player.CharacterAdded:Wait()
local root = character:WaitForChild("HumanoidRootPart")
for _, one in workspace:GetDescendants() do
    if one:IsA("ParticleEmitter") then one:Destroy() end
end
task.wait(1)
root.Anchored = true
character:PivotTo(CFrame.new(-9, 4, -36))
character:WaitForChild("Animate").Enabled = false
for _, track in character.Humanoid.Animator:GetPlayingAnimationTracks() do track:Stop(0) end
workspace.Terrain:FillBlock(CFrame.new(0, 0, -60), Vector3.new(80, 16, 12), Enum.Material.Rock)
local camera = workspace.CurrentCamera
camera.CameraType = Enum.CameraType.Scriptable
camera.CFrame = CFrame.lookAt(Vector3.new(0, 12, -22), Vector3.new(0, 4, -46))
local drawn = game:GetService("AssetService"):CreateEditableImage({Size = Vector2.new(64, 64)})
drawn:DrawRectangle(Vector2.zero, drawn.Size, Color3.new(1, 0, 1), 0, Enum.ImageCombineType.Overwrite)
drawn:DrawCircle(Vector2.new(32, 32), 20, Color3.new(0, 1, 0), 0, Enum.ImageCombineType.Overwrite)
local screen = Instance.new("ScreenGui")
screen.IgnoreGuiInset = true
screen.ResetOnSpawn = false
local shown = Instance.new("ImageLabel")
shown.Position, shown.Size = UDim2.fromOffset(560, 280), UDim2.fromOffset(64, 64)
shown.BorderSizePixel = 0
shown.ImageContent = Content.fromObject(drawn)
shown.Parent = screen
local words = Instance.new("TextLabel")
words.Position, words.Size = UDim2.fromOffset(440, 280), UDim2.fromOffset(110, 64)
words.TextScaled, words.Text = true, "Still here"
words.Parent = screen
screen.Parent = player.PlayerGui
local count = 0
game:GetService("RunService").Heartbeat:Connect(function() count += 1 end)
while task.wait(0.5) do print("steps", count, root.Position) end
