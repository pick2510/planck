# Command line

`planck-cli` does what the viewer does, from scripts. Every viewer action is a command (`planck-cli commands` lists
them by id), run with `planck-cli run FILE --cmd ID='{…}'`.

```sh
planck-cli inspect IR_0001.jpg                    # format, temperatures, camera, measurements (--json)
planck-cli at IR_0001.jpg 240 320 --unit f        # temperature of one pixel
planck-cli render IR_0001.jpg -o view.jpg --mode overlay --edges 50 --palette turbo
planck-cli export IR_0001.jpg -o temps.tiff       # 32-bit float °C (.png: 16-bit centikelvin; .csv: text, °C,
                                                  # --separator semicolon for Excel in German or French)
planck-cli align IR_0001.jpg                      # stored (testo 883, 881: planck's) vs. fitted photo alignment
planck-cli inspect IR_0001.jpg --emissivity 0.9 --distance 3
planck-cli inspect IR_0001.jpg --box 40,30,80,60 --spot 120,90   # own measurements (thermal pixels)
planck-cli inspect IR_0001.jpg --box Door=40,30,80,60 --rename Sp1=Pipe   # named; renamed (by shown name)
planck-cli inspect IR_0001.jpg --line "10,10;70,50" --polyline "Pipe=5,5;40,30;70,8"   # lines, polylines
planck-cli inspect IR_0001.jpg --ellipse "20,10,30,20" --polygon "Roof=5,5;60,8;40,40"  # ellipses, polygons
planck-cli profile IR_0001.jpg --path "10,10;70,50"   # temperature along a line or polyline, as CSV (-o, --json)
planck-cli profile IR_0001.jpg --name Li1 -o li1.csv # along one of the file's lines
planck-cli thumbnail IR_0001.jpg -o thumb.png      # the folder strip's thumbnail
planck-cli run IR_0001.jpg --cmd measure.add='{"items":[{"shape":"40,30"}]}' --cmd analysis.save
planck-cli inspect IR_0001.jpg --no-analysis      # ignore IR_0001.jpg.planck.json (--analysis PATH: another)
planck-cli inspect IR_0001.jpg --project survey.planck-project.json   # the file's analysis from a project
planck-cli compare IR_0001.jpg exported.csv       # pixel by pixel against other software's temperatures
planck-cli at IR_0001.jpg 240 320 --u-emissivity 0.02 --u-reflected 2   # with the uncertainty propagated
planck-cli export IR_0001.jpg -o u.tiff --uncertainty --u-emissivity 0.02   # the uncertainty map (kelvin)
planck-cli export IR_0001.jpg --measurements -o stats.csv   # each measurement's statistics (.json too)
planck-cli inspect IR_0001.jpg --histogram=16          # the image's and each measurement's histogram
planck-cli inspect IR_0001.jpg --box Door=10,10,20,15 --difference "Door max - Sp1"   # a temperature difference
planck-cli inspect IR_0001.jpg --box Door=10,10,20,15 --formula "Index=(Sp1 - reflected) / (Door.max - reflected)" --unit k
planck-cli stitch SR*.BMT -o panorama.tif        # frames from one standpoint as one panorama (docs/stitching.md)
planck-cli stitch f*.tif -o p.tif --fov 30 --min-overlap 0.2 --json   # field of view given; the report as JSON
planck-cli stitch SR*.BMT -o p.tif --refine-fov       # a full circle: the field of view refined from it
planck-cli stitch SR*.BMT -o p.tif --estimate-distortion   # the lens distortion estimated from the overlaps
planck-cli commands                               # every action of the viewer, by id
planck-cli run IR_0001.jpg --cmd view.mode='{"mode":"overlay"}' --cmd export.render='{"path":"view.png"}'
planck-cli mcp                                                # serve planck to an AI agent, in this folder (docs/mcp.md)
planck-cli mcp --read-root ~/thermograms --write-root ~/out   # the same, reading and writing in the folders given
planck-cli mcp --read-root ~/thermograms --write-root ~/out --listen 127.0.0.1:8765   # the same over HTTP (token in PLANCK_MCP_TOKEN)
```

Exit status: 0 success, 1 failure, 2 usage error. With `--json`, stdout holds only JSON.
