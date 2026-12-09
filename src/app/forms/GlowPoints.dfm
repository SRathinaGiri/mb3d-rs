object GlowFrm: TGlowFrm
  Left = 260
  Top = 160
  BorderStyle = bsDialog
  Caption = '@MB:GlowPointsExperimental'
  ClientHeight = 484
  ClientWidth = 1012
  Color = clBtnFace
  Font.Charset = DEFAULT_CHARSET
  Font.Color = clWindowText
  Font.Height = -11
  Font.Name = 'MS Sans Serif'
  Font.Style = []
  OldCreateOrder = False
  Position = poScreenCenter
  OnClose = FormClose
  OnShow = FormShow
  PixelsPerInch = 96
  TextHeight = 13
  object IntroLabel: TLabel
    Left = 12
    Top = 10
    Width = 496
    Height = 34
    AutoSize = False
    Caption = '@MB:DrawsTheSceneAsGlowingLight2'
    WordWrap = True
  end
  object ModeLabel: TLabel
    Left = 12
    Top = 58
    Width = 150
    Height = 13
    Caption = '@MB:Renderer'
  end
  object ModeCmb: TComboBox
    Left = 170
    Top = 54
    Width = 338
    Height = 21
    Style = csDropDownList
    TabOrder = 0
    Items.Strings = (
      '@MB:AutoRecommended'
      '@MB:OrbitTrails'
      '@MB:DIFSGlowShell')
  end
  object SamplesLabel: TLabel
    Left = 12
    Top = 88
    Width = 150
    Height = 13
    Caption = '@MB:SamplesMillions'
  end
  object SamplesEdit: TEdit
    Left = 170
    Top = 84
    Width = 64
    Height = 21
    TabOrder = 1
    Text = '1.0'
  end
  object FilterLabel: TLabel
    Left = 244
    Top = 88
    Width = 38
    Height = 13
    Caption = '@MB:Filter'
  end
  object FilterEdit: TEdit
    Left = 286
    Top = 84
    Width = 44
    Height = 21
    Hint = '@MB:PointRadiusInPixelsSmallerIs'
    ParentShowHint = False
    ShowHint = True
    TabOrder = 2
    Text = '1.0'
  end
  object StereoCheck: TCheckBox
    Left = 344
    Top = 86
    Width = 174
    Height = 17
    Hint = '@MB:RendersBothEyesWithTheDistances'
    Caption = '@MB:StereoCurrentSettings'
    ParentShowHint = False
    ShowHint = True
    TabOrder = 2
  end
  object SizeLabel: TLabel
    Left = 12
    Top = 118
    Width = 150
    Height = 13
    Caption = '@MB:PictureSizePerEye'
  end
  object WidthEdit: TEdit
    Left = 170
    Top = 114
    Width = 64
    Height = 21
    TabOrder = 2
    Text = '640'
  end
  object SizeXLabel: TLabel
    Left = 241
    Top = 118
    Width = 12
    Height = 13
    Caption = 'x'
  end
  object HeightEdit: TEdit
    Left = 260
    Top = 114
    Width = 64
    Height = 21
    TabOrder = 3
    Text = '360'
  end
  object ExposureLabel: TLabel
    Left = 12
    Top = 148
    Width = 150
    Height = 13
    Caption = '@MB:Exposure'
  end
  object ExposureEdit: TEdit
    Left = 170
    Top = 144
    Width = 64
    Height = 21
    TabOrder = 4
    Text = '5.0'
  end
  object SaturationLabel: TLabel
    Left = 260
    Top = 148
    Width = 80
    Height = 13
    Caption = '@MB:Saturation'
  end
  object SaturationEdit: TEdit
    Left = 350
    Top = 144
    Width = 64
    Height = 21
    TabOrder = 5
    Text = '1.0'
  end
  object GlowLabel: TLabel
    Left = 422
    Top = 148
    Width = 36
    Height = 13
    Caption = '@MB:Glow2'
  end
  object GlowEdit: TEdit
    Left = 464
    Top = 144
    Width = 44
    Height = 21
    ParentShowHint = False
    ShowHint = True
    TabOrder = 6
    Text = '1.0'
  end
  object ShiftLabel: TLabel
    Left = 12
    Top = 178
    Width = 150
    Height = 13
    Caption = '@MB:PaletteShiftDegrees'
  end
  object ShiftEdit: TEdit
    Left = 170
    Top = 174
    Width = 64
    Height = 21
    TabOrder = 6
    Text = '0'
  end
  object DepthColorLabel: TLabel
    Left = 260
    Top = 178
    Width = 80
    Height = 13
    Caption = '@MB:DepthColour'
  end
  object DepthColorEdit: TEdit
    Left = 350
    Top = 174
    Width = 64
    Height = 21
    TabOrder = 7
    Text = '0.16'
  end
  object ThicknessLabel: TLabel
    Left = 12
    Top = 208
    Width = 150
    Height = 13
    Caption = '@MB:DIFSThickness'
  end
  object ThicknessEdit: TEdit
    Left = 170
    Top = 204
    Width = 64
    Height = 21
    TabOrder = 8
    Text = '0'
  end
  object ThicknessNote: TLabel
    Left = 244
    Top = 207
    Width = 264
    Height = 30
    AutoSize = False
    Caption = '@MB:N0IsAutomaticOtherwiseAPart'
    WordWrap = True
  end
  object PresetNote: TLabel
    Left = 12
    Top = 304
    Width = 496
    Height = 32
    AutoSize = False
    Caption = '@MB:MoreSamplesShowMoreDetailAnd'
    WordWrap = True
  end
  object OcclusionLabel: TLabel
    Left = 12
    Top = 244
    Width = 150
    Height = 13
    Caption = '@MB:DIFSDepthHandling'
  end
  object OcclusionCmb: TComboBox
    Left = 170
    Top = 240
    Width = 244
    Height = 21
    Hint = '@MB:SoftDepthKeepsTheGlowSee'
    Style = csDropDownList
    ParentShowHint = False
    ShowHint = True
    TabOrder = 9
    Items.Strings = (
      '@MB:Transparent'
      '@MB:SoftDepthRecommended'
      '@MB:OpaqueDepth')
  end
  object ColorPreserveLabel: TLabel
    Left = 12
    Top = 278
    Width = 150
    Height = 13
    Caption = '@MB:ColourPreservation'
  end
  object ColorPreserveEdit: TEdit
    Left = 170
    Top = 274
    Width = 64
    Height = 21
    Hint = '@MB:ColourPreservationHint'
    ParentShowHint = False
    ShowHint = True
    TabOrder = 10
    Text = '0.7'
  end
  object RearVisibilityLabel: TLabel
    Left = 260
    Top = 278
    Width = 104
    Height = 13
    Caption = '@MB:RearVisibility'
  end
  object RearVisibilityEdit: TEdit
    Left = 370
    Top = 274
    Width = 44
    Height = 21
    Hint = '@MB:RearVisibilityHint'
    ParentShowHint = False
    ShowHint = True
    TabOrder = 11
    Text = '0.24'
  end
  object ProgressBar: TProgressBar
    Left = 12
    Top = 344
    Width = 496
    Height = 17
    Max = 1000
    Smooth = True
    TabOrder = 12
  end
  object StatusLabel: TLabel
    Left = 12
    Top = 367
    Width = 496
    Height = 42
    AutoSize = False
    WordWrap = True
  end
  object PreviewBtn: TButton
    Left = 12
    Top = 442
    Width = 110
    Height = 26
    Caption = '@MB:Render'
    TabOrder = 13
    OnClick = PreviewBtnClick
  end
  object SaveBtn: TButton
    Left = 128
    Top = 442
    Width = 120
    Height = 26
    Caption = '@MB:SavePicture2'
    TabOrder = 14
    OnClick = SaveBtnClick
  end
  object CloseBtn: TButton
    Left = 418
    Top = 442
    Width = 90
    Height = 26
    Caption = '@MB:Close'
    TabOrder = 15
    OnClick = CloseBtnClick
  end
  object Image1: TImage
    Left = 520
    Top = 10
    Width = 480
    Height = 458
    Center = True
    Proportional = True
  end
end
