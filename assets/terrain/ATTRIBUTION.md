# Terrain data credits

The heightmaps in this folder were made by `import-terrain` from
[Terrain Tiles on AWS](https://registry.opendata.aws/terrain-tiles/), by Mapzen and
Tilezen. Include these credits wherever the terrain is distributed:

* ArcticDEM terrain data DEM(s) were created from DigitalGlobe, Inc., imagery and
  funded under National Science Foundation awards 1043681, 1559691, and 1542736;
* Australia terrain data © Commonwealth of Australia (Geoscience Australia) 2017;
* Austria terrain data © offene Daten Österreichs – Digitales Geländemodell (DGM)
  Österreich;
* Canada terrain data contains information licensed under the Open Government
  Licence – Canada;
* Europe terrain data produced using Copernicus data and information funded by the
  European Union - EU-DEM layers;
* Global ETOPO1 terrain data U.S. National Oceanic and Atmospheric Administration
* Mexico terrain data source: INEGI, Continental relief, 2016;
* New Zealand terrain data Copyright 2011 Crown copyright (c) Land Information New
  Zealand and the New Zealand Government (All rights reserved);
* Norway terrain data © Kartverket;
* United Kingdom terrain data © Environment Agency copyright and/or database right
  2015. All rights reserved;
* United States 3DEP (formerly NED) and global GMTED2010 and SRTM terrain data
  courtesy of the U.S. Geological Survey.

Changes that `import-terrain` makes to the data: the resolution is changed to fit the size
of the map, spikes and other obvious mistakes are taken out, and near the coast the depth
of the sea is made up, because the data has no usable depths there.

`fiordland` was also corrected by hand. In the source data a flat block about 240 m high
covers the head of Milford Sound and the valley floor behind it. It was replaced by water
and by flat land a few metres high. Importing the area again would bring the block back.

Source of this list: https://github.com/tilezen/joerd/blob/master/docs/attribution.md
